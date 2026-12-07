//! **A redirect is the far end choosing the next address, and it is not
//! followed.**
//!
//! `endpoint` refuses an address outside the allowed ranges, resolves the
//! name itself and pins the request to an address that passed. All of that is
//! undone by one `302`: the endpoint answers the checked address and then
//! names a different one, and a client that follows it has fetched a URL
//! nobody validated — carrying the key. `Policy::none()` is what stops it,
//! and nothing asserted that it was still set.
//!
//! **A test binary of its own, because of the environment variable.**
//! Reaching a stub needs [`LOOPBACK_ALLOWED`], and that variable is read by
//! the strict-policy unit tests, one of which skips itself when it is set. A
//! variable set in that process would silently hollow them out; here it is
//! set in a process that contains nothing else.

use ft_server::endpoint::{models, Refused, LOOPBACK_ALLOWED};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A local endpoint answering every connection with the same raw response.
///
/// Every connection, not one: `models` asks `/models/user` and then falls
/// back to `/models`, so a stub that served once would be unreachable by the
/// time the fallback arrived and the test would pass for the wrong reason.
async fn stub(response: &'static str) -> (u16, tokio::task::JoinHandle<()>) {
    stub_on("127.0.0.1:0", response).await
}

/// The same, bound where the caller says. `localhost` and `127.0.0.1` are not
/// interchangeable here: this machine resolves the name to `::1` first, and
/// the fetch pins to the first address the name gives.
async fn stub_on(bind: &str, response: &'static str) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind(bind).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let serving = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let response = response.to_string();
            tokio::spawn(async move {
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request).await;
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.flush().await;
            });
        }
    });
    (port, serving)
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    std::env::set_var(LOOPBACK_ALLOWED, "1");

    // Somewhere else: a perfectly good endpoint that is not the one anybody
    // asked for.
    let (elsewhere, serving_elsewhere) = stub(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 26\r\n\
         Connection: close\r\n\r\n{\"data\":[{\"id\":\"leaked\"}]}",
    )
    .await;

    // **The instrument first.** If the redirect target were simply
    // unreachable, the assertion below would hold for a client that followed
    // redirects as happily as one that refused. So prove it is reachable, and
    // that reaching it yields the thing that must not appear.
    let reached = models(&format!("http://127.0.0.1:{elsewhere}"), "k")
        .await
        .expect("the redirect target did not answer, so this test proves nothing");
    assert_eq!(
        reached.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["leaked"],
        "the redirect target did not serve the model this test watches for"
    );

    let (redirector, serving_redirector) = stub(Box::leak(
        format!(
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{elsewhere}/models\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_boxed_str(),
    ))
    .await;

    let refused = models(&format!("http://127.0.0.1:{redirector}"), "k")
        .await
        .expect_err("a redirect was followed to an address nobody checked");
    // The 302 is reported as the answer it is, rather than chased.
    assert!(
        refused.to_string().contains("302"),
        "a redirect should be reported as the endpoint's own answer: {refused}"
    );

    serving_elsewhere.abort();
    serving_redirector.abort();
}

/// **The loopback exception still reaches a stub by name.**
///
/// `localhost` is refused by name now, so that refusal has to be off when an
/// operator has deliberately set [`LOOPBACK_ALLOWED`] — otherwise this change
/// would take local development with it, which no test in the main binary
/// could notice.
#[tokio::test]
async fn localhost_still_works_when_the_operator_has_allowed_it() {
    std::env::set_var(LOOPBACK_ALLOWED, "1");

    let (port, serving) = stub_on(
        "localhost:0",
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 26\r\n\
         Connection: close\r\n\r\n{\"data\":[{\"id\":\"leaked\"}]}",
    )
    .await;
    let asked = models(&format!("http://localhost:{port}"), "k").await;
    serving.abort();

    // Binding a name and resolving it can still disagree about whether
    // `localhost` means `::1` or `127.0.0.1`, and that leg is not what this
    // test is about. What it asserts is that the name got *past the policy*:
    // a `Refused::Url` is the exception failing to apply, and anything else
    // is the network.
    match asked {
        Ok(models) => assert_eq!(models.len(), 1),
        Err(why) => assert!(
            !matches!(why, Refused::Url(_)),
            "localhost was refused by policy with the exception set: {why}"
        ),
    }
}

/// The fence still applies to the address a person typed, with the loopback
/// exception in force: it widens loopback and nothing else.
///
/// Here because this is the process where [`LOOPBACK_ALLOWED`] is set, which
/// is the only place the claim can actually be tested.
#[tokio::test]
async fn the_loopback_exception_widens_loopback_and_nothing_else() {
    std::env::set_var(LOOPBACK_ALLOWED, "1");

    for refused in [
        "http://169.254.169.254",
        "http://10.0.0.1",
        "http://192.168.1.1",
        "http://metadata.google.internal",
        "http://168.63.129.16",
    ] {
        assert!(
            models(refused, "k").await.is_err(),
            "{refused} was reachable with the loopback exception set"
        );
    }
}
