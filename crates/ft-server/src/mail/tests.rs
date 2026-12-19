//! The mail path, against a real database and a real SMTP conversation.
//!
//! Three kinds of check, and the split is deliberate. Parsing and precedence
//! are table-driven and need nothing — they are the rules. The configuration
//! surface runs against Postgres, because the thing being asserted is that a
//! secret cannot come back out of it. Delivery runs against
//! [`super::sink::Sink`], so what is asserted is the message that reached a
//! server rather than the arguments a mock was called with.

use super::sink::Sink;
use super::*;
use std::sync::Arc;

/// A database and a vault, for the half of this that is stored.
///
/// **The installation is claimed, like a real one.** The relay's password
/// goes into `secrets`, which carries an organisation and is under the
/// `org_isolation` policy, so writing one needs an organisation to exist and
/// to resolve — and `mail::write` deliberately resolves it from the
/// `installation` row. A fixture that reached for an unguarded handle instead
/// would be testing a path no deployment takes.
///
/// The *read* path needs none of this, which is the point of
/// [`nothing_configured_is_answered_before_an_administrator_exists`] below:
/// it uses a database with no administrator at all.
async fn stored() -> (crate::db::Db, Arc<Vault>) {
    let db = crate::db::Db::open_for_test().await.unwrap();
    crate::accounts::Accounts::new(db.pool().clone())
        .create_first_admin("dan", "first-password")
        .await
        .unwrap();
    let vault = Arc::new(Vault::new(
        db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    ));
    (db, vault)
}

/// One row of the URL table: why it is here, the URL, and what it should mean.
type UrlCase<'a> = (
    &'a str,
    &'a str,
    u16,
    Security,
    Option<&'a str>,
    Option<&'a str>,
);

/// One row of the precedence table: why, the environment, and what it locks.
type LockCase<'a> = (&'a str, Env, &'a [(Field, &'a str)]);

/// A relay on the sink's port, in the clear, with a credential.
fn written_for(sink: &Sink) -> Written {
    Written {
        host: Some("127.0.0.1".into()),
        port: Some(sink.port),
        security: Some(Security::None),
        username: Some("westlabs".into()),
        from: Some("Westlabs Firetower <no-reply@westlabs.com>".into()),
        public_url: Some("https://ft-e1.tail9c2b.ts.net".into()),
    }
}

/* ── The URL, which is the one place a password is parsed ───────────────── */

#[test]
fn the_smtp_url_is_read_the_way_a_provider_prints_it() {
    // scheme and authority, then what it should mean.
    let cases: &[UrlCase] = &[
        (
            "the form mail.md documents",
            "smtps://user:pass@smtp.example.com:465",
            465,
            Security::Tls,
            Some("user"),
            Some("pass"),
        ),
        (
            "starttls is what a bare smtp:// means",
            "smtp://user:pass@smtp.example.com:587",
            587,
            Security::Starttls,
            Some("user"),
            Some("pass"),
        ),
        (
            "no port, on smtps",
            "smtps://user:pass@smtp.example.com",
            465,
            Security::Tls,
            Some("user"),
            Some("pass"),
        ),
        (
            "no port, on smtp",
            "smtp://smtp.example.com",
            587,
            Security::Starttls,
            None,
            None,
        ),
        (
            "unencrypted has to be asked for, and moves the default port",
            "smtp://smtp.example.com?tls=none",
            25,
            Security::None,
            None,
            None,
        ),
        (
            "a relay that wants no credential",
            "smtps://smtp.example.com:465",
            465,
            Security::Tls,
            None,
            None,
        ),
        (
            "a username with no password",
            "smtp://apikey@smtp.example.com:587",
            587,
            Security::Starttls,
            Some("apikey"),
            None,
        ),
        (
            // SES and SendGrid both hand out passwords with these in.
            "percent-encoded, because a password holds / : and @",
            "smtps://user%40acme:p%2Fa%3As%40s@smtp.example.com:465",
            465,
            Security::Tls,
            Some("user@acme"),
            Some("p/a:s@s"),
        ),
        (
            "a bare @ in the password still parses, on the last one",
            "smtps://user:pa@ss@smtp.example.com:465",
            465,
            Security::Tls,
            Some("user"),
            Some("pa@ss"),
        ),
        (
            "a trailing path is ignored rather than refused",
            "smtps://user:pass@smtp.example.com:465/",
            465,
            Security::Tls,
            Some("user"),
            Some("pass"),
        ),
        (
            "an address, bracketed",
            "smtp://[::1]:2525?tls=none",
            2525,
            Security::None,
            None,
            None,
        ),
        (
            "the scheme is not case sensitive",
            "SMTPS://smtp.example.com",
            465,
            Security::Tls,
            None,
            None,
        ),
    ];

    for (why, url, port, security, username, password) in cases {
        let relay = parse_url(url).unwrap_or_else(|_| panic!("{why}: {url}"));
        assert_eq!(relay.port, *port, "{why}");
        assert_eq!(relay.security, *security, "{why}");
        assert_eq!(relay.username.as_deref(), *username, "{why}");
        assert_eq!(
            relay.credential.as_ref().map(|c| c.to_string()).as_deref(),
            *password,
            "{why}"
        );
        assert!(
            relay.host == "smtp.example.com" || relay.host == "::1",
            "{why}: host was {}",
            relay.host
        );
    }
}

#[test]
fn an_smtp_url_that_cannot_be_read_is_refused_and_quotes_nothing() {
    for url in [
        "",
        "smtp.example.com:587",
        "https://smtp.example.com",
        "smtp://",
        "smtp://smtp.example.com:0",
        "smtp://smtp.example.com:notaport",
        "smtp://smtp.example.com:99999",
        // A `tls=` nobody defined. Guessing would be guessing about encryption.
        "smtp://smtp.example.com?tls=maybe",
        "smtp://[::1",
    ] {
        // `is_err` rather than `assert_eq!`, because `Relay` has no `Debug`
        // — it holds the password, and a type that can be formatted is a type
        // that reaches a log line.
        assert!(parse_url(url).is_err(), "{url:?} was read as a relay");
    }
}

/// The refusal has nowhere to put a password, by construction.
///
/// A regression test for the security review's second finding: an
/// authentication secret must not reach a log line or an error body, and a
/// variable that holds one is exactly where that happens.
#[test]
fn the_refusal_cannot_carry_the_password_because_it_has_no_field() {
    let Err(refused) = parse_url("smtp://user:hunter2@host:0") else {
        panic!("a port of 0 was read as a relay");
    };
    assert_eq!(format!("{refused:?}"), "Unreadable");
    // And the copy that reaches the pane names the variable rather than
    // quoting it.
    assert!(copy::UNREADABLE_SMTP_URL.contains(SMTP_URL_ENV));
}

/* ── The origin, which no request can reach ────────────────────────────── */

#[test]
fn an_origin_is_an_origin_or_it_is_nothing() {
    for good in [
        "https://acme.firetower.cloud",
        "http://ft-e1.tail9c2b.ts.net",
        "https://acme.firetower.cloud/",
        "  https://acme.firetower.cloud  ",
        "http://localhost:4400",
    ] {
        assert!(Origin::parse(good).is_some(), "{good:?}");
    }
    for bad in [
        "",
        "acme.firetower.cloud",
        "ftp://acme.firetower.cloud",
        "https://",
        // A path, a query or a fragment would make `link` produce something
        // that is not the link anybody meant.
        "https://acme.firetower.cloud/firetower",
        "https://acme.firetower.cloud?x=1",
        "https://acme.firetower.cloud#x",
    ] {
        assert!(Origin::parse(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn a_link_is_the_origin_and_a_path() {
    let origin = Origin::parse("https://acme.firetower.cloud/").unwrap();
    assert_eq!(origin.as_str(), "https://acme.firetower.cloud");
    assert_eq!(
        origin.link("/api/v1/auth/sso/callback"),
        "https://acme.firetower.cloud/api/v1/auth/sso/callback"
    );
    // A caller that forgets the leading slash gets the same answer, rather
    // than a link with the host and path run together.
    assert_eq!(
        origin.link("api/v1/auth/sso/callback"),
        "https://acme.firetower.cloud/api/v1/auth/sso/callback"
    );
}

/* ── Precedence, per field ─────────────────────────────────────────────── */

#[test]
fn the_environment_locks_the_fields_it_sets_and_says_which_variable() {
    let cases: &[LockCase] = &[
        ("nothing set locks nothing", Env::default(), &[]),
        (
            "the relay url locks five fields, the password among them",
            Env {
                smtp_url: Some("smtps://u:p@h:465".into()),
                ..Default::default()
            },
            &[
                (Field::Host, SMTP_URL_ENV),
                (Field::Port, SMTP_URL_ENV),
                (Field::Security, SMTP_URL_ENV),
                (Field::Username, SMTP_URL_ENV),
                (Field::Secret, SMTP_URL_ENV),
            ],
        ),
        (
            "the from address, on its own",
            Env {
                from: Some("Acme <no-reply@acme.test>".into()),
                ..Default::default()
            },
            &[(Field::From, MAIL_FROM_ENV)],
        ),
        (
            "the public address, on its own",
            Env {
                public_url: Some("https://acme.firetower.cloud".into()),
                ..Default::default()
            },
            &[(Field::PublicUrl, crate::PUBLIC_URL_ENV)],
        ),
    ];

    for (why, env, expected) in cases {
        let locked = locks(env);
        assert_eq!(locked.len(), expected.len(), "{why}");
        for (field, by) in *expected {
            assert_eq!(
                locked_by(env, *field).as_deref(),
                Some(*by),
                "{why} / {field:?}"
            );
        }
        // Every field the table does not name is this administrator's to set.
        for field in [
            Field::Host,
            Field::Port,
            Field::Security,
            Field::Username,
            Field::Secret,
            Field::From,
            Field::PublicUrl,
        ] {
            if !expected.iter().any(|(f, _)| *f == field) {
                assert_eq!(locked_by(env, field), None, "{why} / {field:?}");
            }
        }
    }
}

#[tokio::test]
async fn an_environment_value_outranks_the_stored_row_field_by_field() {
    let (db, vault) = stored().await;
    write(
        db.pool(),
        &vault,
        &Written {
            host: Some("stored.example.com".into()),
            port: Some(2525),
            security: Some(Security::None),
            username: Some("stored".into()),
            from: Some("Stored <stored@example.com>".into()),
            public_url: Some("https://stored.example.com".into()),
        },
        Some("stored-password"),
        "admin",
    )
    .await
    .unwrap();

    // Nothing in the environment: the row is what sends.
    let only_stored = configured(db.pool(), &vault, &Env::default())
        .await
        .unwrap()
        .expect("the stored row is a whole configuration");
    assert_eq!(only_stored.relay.host, "stored.example.com");
    assert_eq!(only_stored.from.email.to_string(), "stored@example.com");
    assert_eq!(only_stored.origin.as_str(), "https://stored.example.com");

    // The From address alone: the relay and the origin are still the row's.
    let from_env = configured(
        db.pool(),
        &vault,
        &Env {
            from: Some("Deployment <no-reply@acme.test>".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(from_env.relay.host, "stored.example.com");
    assert_eq!(from_env.from.email.to_string(), "no-reply@acme.test");
    assert_eq!(from_env.origin.as_str(), "https://stored.example.com");

    // All three: nothing stored is used.
    let all_env = configured(
        db.pool(),
        &vault,
        &Env {
            smtp_url: Some("smtps://env:envpass@env.example.com:465".into()),
            from: Some("Deployment <no-reply@acme.test>".into()),
            public_url: Some("https://acme.firetower.cloud".into()),
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(all_env.relay.host, "env.example.com");
    assert_eq!(all_env.relay.port, 465);
    assert_eq!(all_env.relay.username.as_deref(), Some("env"));
    assert_eq!(all_env.from.email.to_string(), "no-reply@acme.test");
    assert_eq!(all_env.origin.as_str(), "https://acme.firetower.cloud");
}

/// `configured` is *can this be sent with*; `available` is *may this be relied
/// on*. The test send lives in the gap, so they are asserted separately.
#[tokio::test]
async fn no_mail_configured_is_an_answer_rather_than_an_error() {
    let (db, vault) = stored().await;
    let whole = |env: &Env| {
        let env = env.clone();
        let vault = vault.clone();
        let pool = db.pool().clone();
        async move { configured(&pool, &vault, &env).await.unwrap().is_some() }
    };

    // Nothing at all.
    assert!(read(db.pool()).await.unwrap() == Stored::default());
    assert!(!whole(&Env::default()).await);
    assert!(!available(db.pool(), &vault, &Env::default()).await.unwrap());

    // A relay and no From address is not a configuration. There is nothing to
    // put in the envelope, and inventing one would send as an address nobody
    // owns.
    write(
        db.pool(),
        &vault,
        &Written {
            host: Some("smtp.example.com".into()),
            public_url: Some("https://acme.firetower.cloud".into()),
            ..Default::default()
        },
        None,
        "admin",
    )
    .await
    .unwrap();
    assert!(!whole(&Env::default()).await);

    // A relay and a From address and no public address is not one either:
    // every link in every message is built from it, and there is no fallback
    // that is not either a guess or a request header.
    write(
        db.pool(),
        &vault,
        &Written {
            host: Some("smtp.example.com".into()),
            from: Some("Acme <no-reply@acme.test>".into()),
            ..Default::default()
        },
        None,
        "admin",
    )
    .await
    .unwrap();
    assert!(!whole(&Env::default()).await);

    // Every field. That is a whole configuration — and still not something to
    // rely on until a message has got through it, which is the next test.
    write(
        db.pool(),
        &vault,
        &Written {
            host: Some("smtp.example.com".into()),
            from: Some("Acme <no-reply@acme.test>".into()),
            public_url: Some("https://acme.firetower.cloud".into()),
            ..Default::default()
        },
        None,
        "admin",
    )
    .await
    .unwrap();
    assert!(whole(&Env::default()).await);

    // And a `FIRETOWER_SMTP_URL` that cannot be read does not fall through to
    // the row. A deployment configured by its environment must not quietly
    // send through somebody else's relay.
    let unreadable = Env {
        smtp_url: Some("not-a-url".into()),
        ..Default::default()
    };
    assert!(!whole(&unreadable).await);
    assert!(!available(db.pool(), &vault, &unreadable).await.unwrap());
}

/// **A configured relay is not an offerable one until a send has got through.**
///
/// One wrong character in a host or a password is a configuration that looks
/// complete and delivers nothing. On a deployment whose sign-in sequence needs
/// an emailed code that is not a degraded state, it is every account locked out
/// at once — so the method is not offered until delivery has been seen to work.
#[tokio::test]
async fn a_configured_relay_is_not_relied_on_until_a_send_gets_through() {
    let (db, vault) = stored().await;
    let sink = Sink::open().await;
    let settings = written_for(&sink);

    write(db.pool(), &vault, &settings, Some("hunter2"), "admin")
        .await
        .unwrap();

    // A whole configuration, and not yet something to put a door in front of.
    assert!(configured(db.pool(), &vault, &Env::default())
        .await
        .unwrap()
        .is_some());
    assert!(!available(db.pool(), &vault, &Env::default()).await.unwrap());
    assert_eq!(read(db.pool()).await.unwrap().proven_at, None);

    // The test send is what proves it, so it has to run on an unproven relay.
    let config = configured(db.pool(), &vault, &Env::default())
        .await
        .unwrap()
        .unwrap();
    let to = Mailbox::from_str("dan@westlabs.com").unwrap();
    send(
        &config,
        test_message(&config, &to, Some("Westlabs")).unwrap(),
    )
    .await
    .unwrap();
    mark_proven(db.pool(), &Env::default()).await.unwrap();

    assert!(available(db.pool(), &vault, &Env::default()).await.unwrap());
    assert!(read(db.pool()).await.unwrap().proven_at.is_some());
}

/// A change to the settings clears the proof; a save that changed nothing does
/// not.
///
/// A send that got through to the old host says nothing about the new one. The
/// second half is why this compares rather than clearing unconditionally:
/// opening the pane and pressing Save must not be a way to silently turn the
/// code method off.
#[tokio::test]
async fn editing_the_settings_clears_the_proof_and_a_no_op_save_does_not() {
    let (db, vault) = stored().await;
    let sink = Sink::open().await;
    let settings = written_for(&sink);
    write(db.pool(), &vault, &settings, Some("hunter2"), "admin")
        .await
        .unwrap();
    mark_proven(db.pool(), &Env::default()).await.unwrap();
    assert!(available(db.pool(), &vault, &Env::default()).await.unwrap());

    // The same values again, and no password. Nothing changed, so the proof
    // stands.
    write(db.pool(), &vault, &settings, None, "admin")
        .await
        .unwrap();
    assert!(
        available(db.pool(), &vault, &Env::default()).await.unwrap(),
        "a save that changed nothing cleared the proof"
    );

    // Each field on its own, and the password. Every one of these is a reason
    // the last send proves nothing.
    let cases: &[(&str, Written, Option<&str>)] = &[
        (
            "another host",
            Written {
                host: Some("elsewhere.example.com".into()),
                ..settings.clone()
            },
            None,
        ),
        (
            "another port",
            Written {
                port: Some(2525),
                ..settings.clone()
            },
            None,
        ),
        (
            "different encryption",
            Written {
                security: Some(Security::Starttls),
                ..settings.clone()
            },
            None,
        ),
        (
            "another username",
            Written {
                username: Some("somebody-else".into()),
                ..settings.clone()
            },
            None,
        ),
        (
            // A relay that refuses an envelope sender it does not own is the
            // commonest way a configured relay still fails.
            "another From address",
            Written {
                from: Some("Westlabs <hello@westlabs.com>".into()),
                ..settings.clone()
            },
            None,
        ),
        (
            // It cannot be read back to be compared, so writing one always
            // counts as a change.
            "a replaced password",
            settings.clone(),
            Some("a-new-one"),
        ),
        ("a removed password", settings.clone(), Some("")),
        (
            "another public address",
            Written {
                public_url: Some("https://elsewhere.example.com".into()),
                ..settings.clone()
            },
            None,
        ),
    ];

    for (why, written, secret) in cases {
        // Back to proven, so each case starts from the same place.
        write(db.pool(), &vault, &settings, Some("hunter2"), "admin")
            .await
            .unwrap();
        mark_proven(db.pool(), &Env::default()).await.unwrap();

        write(db.pool(), &vault, written, *secret, "admin")
            .await
            .unwrap();
        assert_eq!(
            read(db.pool()).await.unwrap().proven_at,
            None,
            "{why} left the proof standing"
        );
    }
}

/// A test send against the environment's relay files no proof on the stored row.
///
/// The send went through the environment's relay, so stamping the row would be
/// filing a proof against settings that were never tested — and the day the
/// variable came out of the container that row would read as proven on the
/// strength of somebody else's relay.
#[tokio::test]
async fn proving_the_environments_relay_does_not_stamp_the_stored_row() {
    let (db, vault) = stored().await;
    let sink = Sink::open().await;
    write(db.pool(), &vault, &written_for(&sink), None, "admin")
        .await
        .unwrap();

    let env = Env {
        smtp_url: Some("smtps://relay:envpass@smtp.postmarkapp.com:465".into()),
        ..Default::default()
    };
    mark_proven(db.pool(), &env).await.unwrap();

    assert_eq!(
        read(db.pool()).await.unwrap().proven_at,
        None,
        "the stored row was stamped by a test of the environment's relay"
    );
    // The environment's own answer is unaffected: it never needed the row.
    assert_eq!(
        proven(&read(db.pool()).await.unwrap(), &env),
        Some(Proof::Environment)
    );
    // And with the variable gone, the row is honest about never having been
    // tested.
    assert_eq!(
        proven(&read(db.pool()).await.unwrap(), &Env::default()),
        None
    );
}

/// **The environment's relay is not gated, and gating it would cause the harm
/// the gate prevents.**
///
/// A hosted instance is configured by the variables its container was started
/// with, by an operator who never sees this pane. A gate there would mean
/// booting with the code method unavailable and no way to enable it from inside
/// the product — a guaranteed lockout in place of a possible one.
#[tokio::test]
async fn a_relay_the_environment_names_needs_no_test_to_be_relied_on() {
    let (db, vault) = stored().await;
    let env = Env {
        smtp_url: Some("smtps://relay:envpass@smtp.postmarkapp.com:465".into()),
        from: Some("Acme <no-reply@acme.test>".into()),
        public_url: Some("https://acme.firetower.cloud".into()),
    };

    assert_eq!(read(db.pool()).await.unwrap().proven_at, None);
    assert!(
        available(db.pool(), &vault, &env).await.unwrap(),
        "a hosted instance booted with the code method unavailable"
    );
}

/* ── The secret, which is written and never read back ──────────────────── */

#[tokio::test]
async fn the_row_says_whether_there_is_a_password_and_nothing_more() {
    let (db, vault) = stored().await;
    let plain = Written {
        host: Some("smtp.example.com".into()),
        from: Some("Acme <no-reply@acme.test>".into()),
        public_url: Some("https://acme.firetower.cloud".into()),
        username: Some("westlabs".into()),
        ..Default::default()
    };

    write(db.pool(), &vault, &plain, Some("hunter2"), "admin")
        .await
        .unwrap();
    let row = read(db.pool()).await.unwrap();
    assert!(row.has_secret);

    // The whole row, rendered. Nothing in it is the password, and there is no
    // field it could be in.
    let rendered = format!("{row:?}");
    assert!(!rendered.contains("hunter2"), "{rendered}");

    // Nor is it in the table. Asserted against the columns rather than
    // against the reader, so a column added later without thinking is caught
    // here rather than in a mailbox.
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns \
         WHERE table_name = 'mail_settings' AND table_schema = current_schema()",
    )
    .fetch_all(db.pool())
    .await
    .unwrap();
    assert!(columns.contains(&"has_secret".to_string()));
    for column in &columns {
        assert!(
            !column.contains("password") && !column.contains("secret") || column == "has_secret",
            "mail_settings.{column} looks like somewhere a secret could be stored"
        );
    }
    let any: Option<String> = sqlx::query_scalar(
        "SELECT host || coalesce(username,'') || coalesce(mail_from,'') || coalesce(public_url,'') \
         FROM mail_settings WHERE singleton",
    )
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert!(!any.unwrap_or_default().contains("hunter2"));
}

#[tokio::test]
async fn an_omitted_password_is_kept_and_an_empty_one_is_removed() {
    let (db, vault) = stored().await;
    let plain = Written {
        host: Some("smtp.example.com".into()),
        from: Some("Acme <no-reply@acme.test>".into()),
        public_url: Some("https://acme.firetower.cloud".into()),
        username: Some("westlabs".into()),
        ..Default::default()
    };

    write(db.pool(), &vault, &plain, Some("first"), "admin")
        .await
        .unwrap();
    assert!(read(db.pool()).await.unwrap().has_secret);

    // Saving the form again without the password keeps it. The pane cannot
    // send it back, because nothing can read it back.
    write(db.pool(), &vault, &plain, None, "admin")
        .await
        .unwrap();
    assert!(read(db.pool()).await.unwrap().has_secret);
    let kept = configured(db.pool(), &vault, &Env::default())
        .await
        .unwrap()
        .unwrap();
    assert!(kept.relay.has_secret());

    // *Replace* writes a new one.
    write(db.pool(), &vault, &plain, Some("second"), "admin")
        .await
        .unwrap();
    assert!(read(db.pool()).await.unwrap().has_secret);

    // And an empty one takes it away, from the row and from the vault.
    write(db.pool(), &vault, &plain, Some(""), "admin")
        .await
        .unwrap();
    assert!(!read(db.pool()).await.unwrap().has_secret);
    let org = where_the_secret_is_filed(db.pool()).await.unwrap();
    assert!(!vault.holds(secret_key(&org)).await.unwrap());
}

/* ── Delivery, asserted on the message that arrived ────────────────────── */

#[tokio::test]
async fn a_test_send_delivers_the_message_a_person_would_read() {
    let (db, vault) = stored().await;
    let sink = Sink::open().await;
    write(
        db.pool(),
        &vault,
        &written_for(&sink),
        Some("hunter2"),
        "admin",
    )
    .await
    .unwrap();

    let config = configured(db.pool(), &vault, &Env::default())
        .await
        .unwrap()
        .unwrap();
    let to = Mailbox::from_str("dan@westlabs.com").unwrap();
    let message = test_message(&config, &to, Some("Westlabs")).unwrap();
    send(&config, message).await.expect("the sink takes it");

    let delivered = sink.only();
    assert_eq!(delivered.mail_from, "no-reply@westlabs.com");
    assert_eq!(delivered.rcpt_to, vec!["dan@westlabs.com".to_string()]);
    assert!(
        delivered.authenticated,
        "the stored credential was never offered"
    );
    assert_eq!(
        delivered.header("Subject").as_deref(),
        Some("Test message from Westlabs on Firetower")
    );
    assert!(delivered.carries("Sign-in codes and invitations will reach this address."));
    assert!(delivered.carries("Nothing was changed and nothing else was sent."));
    // The password is in the session and not in the message.
    assert!(!delivered.carries("hunter2"));
}

/// A1's second half, and the reason the pane has a *Test it* section at all.
#[tokio::test]
async fn a_refused_send_reports_what_the_server_actually_said() {
    let (db, vault) = stored().await;
    let said = "535 5.7.8 Error: authentication failed";
    let sink = Sink::refusing(said).await;
    write(
        db.pool(),
        &vault,
        &written_for(&sink),
        Some("wrong"),
        "admin",
    )
    .await
    .unwrap();

    let config = configured(db.pool(), &vault, &Env::default())
        .await
        .unwrap()
        .unwrap();
    let to = Mailbox::from_str("dan@westlabs.com").unwrap();
    let message = test_message(&config, &to, Some("Westlabs")).unwrap();
    let refused = send(&config, message)
        .await
        .expect_err("the sink refuses it");

    let reported = format!("{refused}");
    assert!(
        reported.contains("authentication failed") || reported.contains("5.7.8"),
        "the transport's own answer was lost: {reported}"
    );
    assert!(
        !reported.contains("wrong"),
        "the credential reached the error: {reported}"
    );
    assert!(
        sink.delivered().is_empty(),
        "a refused send delivered something"
    );
}

/// A4, and the finding behind it.
///
/// Every link is built from configuration. There is no `Host` header anywhere
/// in this path — the message is built from a [`Config`] and a [`Mailbox`],
/// neither of which a request can reach — so the test that matters is that
/// changing what a request *could* say changes nothing about what arrives.
/// The API-level half of this, with a forged header on a real request, is in
/// `api/mail.rs`.
#[tokio::test]
async fn every_link_is_built_from_the_configured_address() {
    let (db, vault) = stored().await;
    let sink = Sink::open().await;
    let mut written = written_for(&sink);
    written.public_url = Some("https://ft-e1.tail9c2b.ts.net".into());
    write(db.pool(), &vault, &written, None, "admin")
        .await
        .unwrap();

    let config = configured(db.pool(), &vault, &Env::default())
        .await
        .unwrap()
        .unwrap();
    let to = Mailbox::from_str("dan@westlabs.com").unwrap();
    send(
        &config,
        test_message(&config, &to, Some("Westlabs")).unwrap(),
    )
    .await
    .unwrap();

    let delivered = sink.only();
    assert!(delivered.carries("https://ft-e1.tail9c2b.ts.net"));

    // And with the variable set, the variable wins — which is what a hosted
    // deployment relies on.
    let config = configured(
        db.pool(),
        &vault,
        &Env {
            public_url: Some("https://acme.firetower.cloud".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .unwrap();
    send(
        &config,
        test_message(&config, &to, Some("Westlabs")).unwrap(),
    )
    .await
    .unwrap();
    let delivered = sink.delivered();
    assert_eq!(delivered.len(), 2);
    assert!(delivered[1].carries("https://acme.firetower.cloud"));
    assert!(!delivered[1].carries("ft-e1.tail9c2b.ts.net"));
}

#[tokio::test]
async fn a_relay_that_wants_no_credential_is_sent_to_without_one() {
    let (db, vault) = stored().await;
    let sink = Sink::open().await;
    let mut written = written_for(&sink);
    written.username = None;
    write(db.pool(), &vault, &written, None, "admin")
        .await
        .unwrap();

    let config = configured(db.pool(), &vault, &Env::default())
        .await
        .unwrap()
        .unwrap();
    let to = Mailbox::from_str("dan@westlabs.com").unwrap();
    send(
        &config,
        test_message(&config, &to, Some("Westlabs")).unwrap(),
    )
    .await
    .unwrap();

    assert!(!sink.only().authenticated);
}

#[test]
fn the_test_message_names_the_firetower_it_came_from() {
    let origin = Origin::parse("https://acme.firetower.cloud").unwrap();

    let named = copy::test_message(Some("Westlabs"), &origin);
    assert_eq!(named.subject, "Test message from Westlabs on Firetower");
    assert!(named.body.contains("https://acme.firetower.cloud"));

    // Before the setup wizard has been finished there is no name, and the
    // subject says Firetower rather than an invented one.
    let unnamed = copy::test_message(None, &origin);
    assert_eq!(unnamed.subject, "Test message from Firetower");
}

/// **A Firetower whose organisation is called Firetower says it once.**
///
/// `{name} on Firetower` is two facts — which organisation, which product —
/// right up until they are the same word. Firetower Cloud's organisation is
/// named `Firetower`; `/bootstrap` on `cloud.usefiretower.com` answers it. So
/// the first message every cloud customer ever received read *Set-up code for
/// Firetower on Firetower*.
///
/// **Both halves are pinned, and the second half is the one that matters.**
/// Collapsing the collision is one line, and the wrong one line flattens
/// every organisation's name out of every subject on every self-hosted
/// install — where the name is the only thing telling one Firetower from
/// another. A test that checked only the collapse would go green on exactly
/// that regression.
#[test]
fn an_organisation_named_for_the_product_is_named_once() {
    let origin = Origin::parse("https://acme.firetower.cloud").unwrap();

    /* The collision, on all three messages that carry the name. */
    assert_eq!(
        copy::first_signin_code(Some("Firetower"), "123456", 15).subject,
        "Set-up code for Firetower"
    );
    assert_eq!(
        copy::sign_in_code(Some("Firetower"), "123456", 15).subject,
        "Sign-in code for Firetower: 123456"
    );
    assert_eq!(
        copy::test_message(Some("Firetower"), &origin).subject,
        "Test message from Firetower"
    );

    /* The body carries the same name and does not say it twice either. */
    assert!(
        copy::first_signin_code(Some("Firetower"), "123456", 15)
            .body
            .starts_with("Your code for Firetower:"),
        "the body still says it twice"
    );

    /* Casing and surrounding space are the same collision, not a new one. */
    assert_eq!(
        copy::first_signin_code(Some(" firetower "), "123456", 15).subject,
        "Set-up code for Firetower"
    );

    /* ── The half that must not move ─────────────────────────────────────
    A self-hoster's organisation is not the product, and its name is what
    tells their Firetower from anybody else's in a mailbox. */
    assert_eq!(
        copy::first_signin_code(Some("Acme"), "123456", 15).subject,
        "Set-up code for Acme on Firetower"
    );
    assert_eq!(
        copy::sign_in_code(Some("Acme"), "123456", 15).subject,
        "Sign-in code for Acme on Firetower: 123456"
    );
    assert_eq!(
        copy::test_message(Some("Acme"), &origin).subject,
        "Test message from Acme on Firetower"
    );
    assert!(
        copy::first_signin_code(Some("Acme"), "123456", 15)
            .body
            .starts_with("Your code for Acme on Firetower:"),
        "a self-hoster's body lost the organisation's name"
    );

    /* An organisation that merely contains the word keeps all of it, which
    is what tells this apart from a `contains` written in a hurry. */
    assert_eq!(
        copy::first_signin_code(Some("Firetower Fans"), "123456", 15).subject,
        "Set-up code for Firetower Fans on Firetower"
    );

    /* And the installation nobody has named yet, unchanged. */
    assert_eq!(
        copy::first_signin_code(None, "123456", 15).subject,
        "Set-up code for Firetower"
    );
}

/* ── The acceptance test: a deployment that never configures mail ───────── */

/// **A deployment that has never configured mail answers the question, on a
/// database nobody has even finished setting up.**
///
/// This is the property that makes the mail layer shippable on its own, and
/// it is about the *not*-sending rather than the sending. Almost every
/// self-hosted install will never set an SMTP server, and for all of them
/// "can this Firetower send email" has to be a sentence the product can say
/// cleanly — `None`, `false`, an empty [`Stored`] — rather than an error
/// somebody has to catch.
///
/// **No administrator, deliberately.** [`stored`] claims the installation
/// because the vault needs one; this uses a database that has not been
/// claimed, which is the state a brand-new container is in between the
/// migrations running and the first administrator being created, and the
/// state the door asks from. There is no organisation to resolve here at all.
///
/// The two assertions below it are the controls, and without them this test
/// would pass against a mail layer that only worked by luck.
#[tokio::test]
async fn nothing_configured_is_answered_before_an_administrator_exists() {
    let db = crate::db::Db::open_for_test().await.unwrap();
    let vault = Arc::new(Vault::new(
        db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    ));

    // Nothing has claimed this installation, so there is no organisation.
    assert!(
        crate::org::of_installation(db.pool()).await.is_err(),
        "this test is only worth anything on an unclaimed installation"
    );

    // And every question the product asks about mail is still answerable.
    assert_eq!(read(db.pool()).await.unwrap(), Stored::default());
    assert!(configured(db.pool(), &vault, &Env::default())
        .await
        .unwrap()
        .is_none());
    assert!(!available(db.pool(), &vault, &Env::default()).await.unwrap());
    assert_eq!(proven(&Stored::default(), &Env::default()), None);
    assert!(locks(&Env::default()).is_empty());
}

/// **Why [`read`] is on an unguarded handle, measured rather than argued.**
///
/// The control for the test above. `mail_settings` carries no `org_id`, so no
/// `org_isolation` policy applies to it and the guard is not filtering
/// anything — but the guard *refuses* a statement whose organisation it cannot
/// resolve, and an unclaimed installation has none. So the same `SELECT` that
/// `read` runs comes back empty through `Pool::unguarded` and comes back as an
/// **error** on the default handle.
///
/// Put `read` on the default path and the previous test goes red, which is the
/// point: the opt-out there is load-bearing and this is what it is holding up.
///
/// **The second half answers the other thing that could have been wrong.**
/// `firetower_tenant` is granted on every table that existed when
/// `20261206120000_row_level_security.sql` ran; `mail_settings` did not exist
/// then, and is reached by that migration's `alter default privileges` or not
/// at all. If that grant had missed, a guarded read would fail with
/// `permission denied` on **every** installation rather than only on an
/// unclaimed one — so the same statement is run again once the installation is
/// claimed, where it has to succeed. Two failures that look alike from the
/// outside, told apart by executing both.
#[tokio::test]
async fn the_same_read_on_a_guarded_handle_is_refused_until_there_is_an_organisation() {
    const UNFILTERED: &str = "SELECT count(*) FROM mail_settings";

    let db = crate::db::Db::open_for_test().await.unwrap();

    // Unclaimed: the guard has no organisation to hold the statement to.
    let refused = sqlx::query_scalar::<_, i64>(UNFILTERED)
        .fetch_one(db.pool())
        .await;
    assert!(
        refused.is_err(),
        "the guarded handle answered a statement it could not resolve an \
         organisation for — if this is now allowed, `mail::read` does not need \
         its opt-out and should lose it"
    );

    // Claimed: the same statement, the same handle, and now it has to work —
    // or the tenant role was never granted this table and the opt-out is
    // papering over a missing grant rather than over a resolution.
    crate::accounts::Accounts::new(db.pool().clone())
        .create_first_admin("dan", "first-password")
        .await
        .unwrap();
    let rows = sqlx::query_scalar::<_, i64>(UNFILTERED)
        .fetch_one(db.pool())
        .await
        .expect(
            "a guarded read of mail_settings on a claimed installation. A \
             `permission denied` here means the row-level-security \
             migration's `alter default privileges` did not reach a table \
             added after it, which would be a defect in that migration rather \
             than in this module",
        );
    assert_eq!(rows, 0, "nothing has written the settings row");
}

/* ── Whose secret it is ─────────────────────────────────────────────────── */

/// **The relay's password is filed under the installation's organisation, and
/// the answer does not depend on who is asking.**
///
/// [`super::where_the_secret_is_filed`] carries the argument; this is the
/// check, because the argument is the kind that stays true in a comment while
/// the code stops obeying it. Resolving the organisation from a `Principal`
/// instead would pass every other test in this file — the fixtures have one
/// organisation, so the caller's organisation and the installation's are the
/// same string.
///
/// The second half is the control, and it is the failure mode spelled out
/// rather than described: asking for this row **under another organisation's
/// name** finds nothing, which is what an administrator in organisation B
/// would get if the secret were filed under whoever saved it — `has_secret`
/// on the shared settings row still `true`, and nothing to open.
///
/// ## What the vault-keying ticket changed here, and why it is the point
///
/// The third assertion used to read the other way round: a vault whose
/// **pool** was keyed to another organisation could not reach this row *by
/// any key*, because `Vault` ran every statement on its own handle and the
/// `org_isolation` policy was set from that. It was a true statement about
/// the build that shipped it and it described the mechanism rather than the
/// requirement — and it is now false by design.
///
/// `Vault` opens each statement from the organisation on the `Key`. So a
/// handle keyed anywhere still reaches this row when the key names the
/// installation's organisation, and that is **what mail needs rather than
/// something it tolerates**: one relay sends for every organisation on the
/// deployment, `mail_settings` is a singleton with no `org_id`, and a request
/// acting in organisation B has to be able to send email. The old behaviour
/// only looked correct because `AppState::acting_in` never moves `vault`, so
/// production never built the handle this test builds by hand.
///
/// **It is not a widening.** The organisation on the key is the only thing
/// that reaches the row, and it has no public constructor: `secret_key` is
/// private to this module and takes what `where_the_secret_is_filed`
/// resolved. An administrator in organisation B asking `api::secrets` for
/// `mail/smtp` builds `Key::of(B, …)` and gets nothing, which is the second
/// assertion below and is unchanged.
#[tokio::test]
async fn the_relays_password_is_filed_under_the_installation_not_the_caller() {
    let db = crate::db::Db::open_for_test().await.unwrap();
    crate::accounts::Accounts::new(db.pool().clone())
        .create_first_admin("dan", "first-password")
        .await
        .unwrap();
    let home = crate::org::of_installation(db.pool()).await.unwrap();

    // One root key, two vaults over it, so the only difference between them
    // is which organisation their pool is keyed to.
    let root = crate::vault::crypto::RootKey::generate();
    let ours = Vault::new(db.pool().clone(), root.clone());
    let elsewhere = Vault::new(db.pool().as_org("org_globex"), root);
    let next_door = crate::org::Org::resolved("org_globex");

    let settings = Written {
        host: Some("smtp.example.com".into()),
        from: Some("Acme <no-reply@acme.test>".into()),
        public_url: Some("https://acme.firetower.cloud".into()),
        username: Some("acme".into()),
        ..Default::default()
    };
    write(db.pool(), &ours, &settings, Some("hunter2"), "dan")
        .await
        .unwrap();

    // Filed where the installation says, which is also the only organisation
    // the guarded handle will show a row from.
    assert_eq!(
        where_the_secret_is_filed(db.pool()).await.unwrap(),
        home,
        "the password must be filed under the installation's organisation"
    );
    let filed: Vec<String> =
        sqlx::query_scalar("SELECT org_id FROM secrets WHERE scope = $1 AND name = 'smtp'")
            .bind(crate::vault::MAIL)
            .fetch_all(db.pool())
            .await
            .unwrap();
    assert_eq!(
        filed,
        vec![home.as_str().to_string()],
        "one row, under the installation's organisation. An empty answer here \
         is the password having been filed under somebody's own organisation \
         instead, which the policy on `secrets` then hides from the \
         deployment"
    );

    // And it opens, on the path a send takes.
    let config = configured(db.pool(), &ours, &Env::default())
        .await
        .unwrap()
        .expect("a whole configuration");
    assert!(config.relay.has_secret());

    // The control, and the one that carries the claim: asking **under the
    // organisation next door's name** finds nothing. That is the state an
    // administrator in organisation B would be in if `secret_key` resolved
    // the caller rather than the installation — a settings row saying
    // `has_secret` and no password behind it.
    assert!(
        !elsewhere.holds(secret_key(&next_door)).await.unwrap(),
        "nothing was ever written under the organisation next door"
    );

    // And the key is what reaches the row, not the handle. `elsewhere`'s pool
    // is keyed to `org_globex`; `secret_key(&home)` names the installation's
    // organisation, and `Vault` opens the statement from the key — so this
    // opens, which is what lets a request acting in any organisation send
    // email through the one relay the deployment has.
    //
    // **This assertion was inverted before the vault-keying ticket**, and the
    // doc comment above says why the old form described the mechanism rather
    // than the requirement.
    assert_eq!(
        elsewhere
            .get(secret_key(&home), "sending email")
            .await
            .unwrap()
            .as_deref()
            .map(String::as_str),
        Some("hunter2"),
        "the relay's password has to be reachable from a handle keyed \
         anywhere, because the organisation that reaches it is on the key and \
         is the installation's. If this is `None`, `Vault` is keying its \
         statements from its own pool again and a request acting in a second \
         organisation cannot send email"
    );
}
