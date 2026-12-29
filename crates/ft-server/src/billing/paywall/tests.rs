//! The gate itself, against a real database and a real socket.
//!
//! **Why a socket and not a fake `Selling`.** What separates *a live
//! subscription* from *a cancelled one* from *Firetower Cloud is down* is the
//! network, and all three have to stay apart all the way through this module.
//! A mocked client would be this repository asserting its own beliefs about a
//! type it owns — `api::selling::tests::CloudStub` makes the same call for
//! the same reason, and this is that arrangement with the bodies this module
//! reads.
//!
//! The router-level half — which routes stay open while unpaid, and that a
//! self-hoster's do not change — is in `api::selling::tests`, driving the
//! shipped application rather than this type.

use super::*;
use crate::db::Db;

/// A Firetower Cloud that answers one body, on a real socket, counting what
/// it was asked.
struct CloudStub {
    selling: Arc<Selling>,
    asked: Arc<Mutex<Vec<String>>>,
    _serving: tokio::task::JoinHandle<()>,
}

impl CloudStub {
    async fn answering(body: &'static str) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let recording = asked.clone();
        let serving = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut scratch = [0u8; 4096];
                let read = socket.read(&mut scratch).await.unwrap_or(0);
                recording
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&scratch[..read]).to_string());
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(answer.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        Self {
            selling: Arc::new(
                Selling::new(format!("http://127.0.0.1:{port}"), "a-credential").expect("a client"),
            ),
            asked,
            _serving: serving,
        }
    }

    fn asked_count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

/// What Firetower Cloud answers for an organisation somebody is paying for.
const LIVE: &str = r#"{"orgId":"o_x","stripeSubscriptionId":"sub_live","plan":"team",
    "seats":3,"priceCentsPerSeat":2500,"monthlyCents":7500,"currency":"USD","status":"active"}"#;

/// And for one that intended to buy and never finished — the hole this whole
/// module is about. The contract documents exactly this shape.
const NEVER_SUBSCRIBED: &str = r#"{"orgId":"o_x","stripeSubscriptionId":null,"plan":"team",
    "seats":1,"priceCentsPerSeat":2500,"monthlyCents":2500,"currency":"USD","status":"incomplete"}"#;

/// And for one whose subscription has definitively ended. **The id is still
/// there**, because the far side keeps one row per organisation with no
/// history — which is why the status has to be read at all.
const CANCELLED: &str = r#"{"orgId":"o_x","stripeSubscriptionId":"sub_live","plan":"team",
    "seats":3,"priceCentsPerSeat":2500,"monthlyCents":7500,"currency":"USD","status":"canceled"}"#;

/// Firetower Cloud at an address nothing is listening on.
///
/// The outage, made the way an outage is made rather than by a flag: the
/// connection is refused, `reqwest` says so, and `CloudError::Unavailable` is
/// what comes out the other end.
fn unreachable() -> Arc<Selling> {
    Arc::new(
        Selling::new("http://127.0.0.1:1/unreachable-on-purpose", "a-credential")
            .expect("a client"),
    )
}

struct Fixture {
    db: Db,
    accounts: Accounts,
    /// The organisation this Firetower *is*.
    installation: Org,
}

async fn fixture() -> Fixture {
    let (db, _admin) = Db::open_for_test_owned().await.expect("a test database");
    let accounts = Accounts::new(db.pool().clone());
    let installation = Org::resolved(db.org().await.expect("the installation's organisation"));
    Fixture {
        db,
        accounts,
        installation,
    }
}

impl Fixture {
    fn paywall(&self, selling: Option<Arc<Selling>>) -> Paywall {
        Paywall::selling(selling, self.accounts.clone(), self.db.clone())
    }

    /// A customer's organisation: a row that is not the installation's.
    ///
    /// Written directly, because what is under test is the gate rather than
    /// how an organisation comes to exist. `api::selling::tests` drives the
    /// real `adopt_organization` through the real router.
    ///
    /// **On the guarded handle**, which needs no opt-out and is worth saying
    /// out loud: `organizations` is keyed by `id` and carries no `org_id`
    /// column, so the sweep in `20261206120000_row_level_security.sql` — which
    /// asks the catalogue for tables with one — puts no policy on it. There
    /// is nothing here for a guard to hide.
    async fn an_organisation(&self, id: &str) -> Org {
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
            .bind(id)
            .bind("Acme")
            .execute(self.db.pool())
            .await
            .expect("an organisation");
        Org::resolved(id)
    }

    /// Put the confirmation this far into the past.
    async fn confirmed_ago(&self, org: &Org, ago: chrono::Duration) {
        sqlx::query("UPDATE organizations SET subscription_seen_at = $2 WHERE id = $1")
            .bind(org.as_str())
            .bind(chrono::Utc::now() - ago)
            .execute(self.db.pool())
            .await
            .expect("a confirmation");
    }

    async fn confirmation(&self, org: &Org) -> Option<chrono::DateTime<chrono::Utc>> {
        self.accounts
            .subscription_seen(org)
            .await
            .expect("reading the confirmation")
    }
}

// ── 1. the self-hoster, which is the hardest rule in the brief ─────────────

/// **A Firetower that sells nothing gates nobody.**
///
/// Almost every Firetower is self-hosted, and a paywall leaking onto one
/// would be worse than any number of free accounts. The organisation here is
/// in the worst state the gate knows: not the installation's own, and with no
/// confirmation of any subscription ever. On a cloud deployment that is
/// refused — the test below is that same organisation refused — and here it
/// must not be.
///
/// **This is one of the two tests a mutation has to redden.** Anything that
/// makes `nothing_is_sold` consult the column, the network or the
/// installation id fails here.
#[tokio::test]
async fn a_self_hosted_installation_is_never_gated() {
    let fixture = fixture().await;
    let theirs = fixture.an_organisation("org_self_hosted").await;

    let paywall = fixture.paywall(None);
    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Allowed,
        "a self-hosted installation refused a request in its own \
         organisation. Nobody on that deployment can buy anything, so there \
         is no screen this refusal could send them to"
    );
    assert!(
        !paywall.sells_organisations(),
        "a deployment with no Firetower Cloud is reporting that it sells \
         organisations, so the interface will offer a buy flow that 404s"
    );

    // **The control, and without it the assertion above holds just as well
    // for a build where `admits` always allowed.** Same database, same
    // organisation, same absence of a confirmation — the only thing that
    // moves is whether this deployment has a Firetower Cloud.
    assert_eq!(
        fixture
            .paywall(Some(unreachable()))
            .admits(&theirs)
            .await
            .expect("an answer"),
        Admission::Unpaid,
        "the control: the same organisation on a deployment that sells is \
         refused. Without this, the self-hoster assertion above would pass \
         on a build with no paywall in it at all"
    );
}

/// **Nothing is read, either.** A deployment that sells nothing does not
/// query, does not resolve the installation and does not call out.
///
/// Asserted by taking both away: the database is dropped before the question
/// is asked, so a `Paywall` that reached for either would fail rather than
/// answer. `Default` is tested beside it because that is the value every
/// `Gate` built without a `Selling` carries — `upgrade.rs` has three of them
/// — and a default that gated would be a paywall nobody switched on.
#[tokio::test]
async fn a_deployment_that_sells_nothing_asks_nothing() {
    let org = Org::resolved("org_nobody_asked_about");

    // A pool pointed at a port nothing is listening on, opened lazily so
    // that building it connects to nothing. Any statement through it fails,
    // which is the point: this is how "asks nothing" is asserted rather than
    // asserted about.
    let raw = || {
        sqlx::postgres::PgPool::connect_lazy("postgres://nobody@127.0.0.1:1/nothing")
            .expect("a pool that connects to nothing until it is used")
    };
    let nowhere = || crate::db::Pool::over(raw(), crate::db::pool::Settings::chosen());
    let no_database = || crate::db::Db::adopt(raw());

    for (what, paywall) in [
        ("nothing_is_sold", Paywall::nothing_is_sold()),
        ("default", Paywall::default()),
        (
            "selling(None)",
            Paywall::selling(None, Accounts::new(nowhere()), no_database()),
        ),
    ] {
        assert_eq!(
            paywall.admits(&org).await.expect("an answer"),
            Admission::Allowed,
            "{what} refused somebody, or went looking for a database to \
             refuse them with"
        );
    }
}

// ── 2. the installation's own organisation ─────────────────────────────────

/// **The box's own organisation is never gated.**
///
/// `installation.org_id` belongs to the deployment rather than to a customer.
/// Nobody bought it, `create_my_organisation` refuses to register it for
/// billing, and the `admin` account administers it — so gating it locks the
/// operator out of their own control plane on the first request after an
/// upgrade. It is the same row the delete feature had to refuse.
///
/// The cloud is unreachable here on purpose: if this check were ordered after
/// the network ask rather than before it, the operator would be locked out
/// every time Firetower Cloud hiccuped, and this would catch it.
#[tokio::test]
async fn the_installations_own_organisation_is_never_gated() {
    let fixture = fixture().await;
    let paywall = fixture.paywall(Some(unreachable()));

    assert_eq!(
        paywall
            .admits(&fixture.installation)
            .await
            .expect("an answer"),
        Admission::Allowed,
        "the organisation this Firetower runs as was refused. Nobody ever \
         bought it and nobody can, so this is the operator locked out of \
         their own deployment with no way back in"
    );
    assert_eq!(
        fixture.confirmation(&fixture.installation).await,
        None,
        "the installation's organisation was given a subscription \
         confirmation. It has no subscription and must never need one"
    );

    // The control: a different organisation on the same deployment, in the
    // same state, is refused. Without it this passes on a build that gates
    // nobody.
    let theirs = fixture.an_organisation("org_a_customer").await;
    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Unpaid,
        "the control: an organisation that is not the installation's is \
         refused"
    );
}

// ── 3. the hole ────────────────────────────────────────────────────────────

/// **An organisation nobody paid for is refused**, which is the ticket.
///
/// Step 1 of the buy flow writes the organisation and adopts the caller into
/// it, so this is the exact state somebody reaches by pressing through the
/// first screen and closing the tab: a real membership, a real session, and
/// no subscription anywhere.
#[tokio::test]
async fn an_organisation_that_was_never_paid_for_is_refused() {
    let fixture = fixture().await;
    let stub = CloudStub::answering(NEVER_SUBSCRIBED).await;
    let theirs = fixture.an_organisation("org_closed_the_tab").await;

    assert_eq!(
        fixture
            .paywall(Some(stub.selling.clone()))
            .admits(&theirs)
            .await
            .expect("an answer"),
        Admission::Unpaid,
        "an organisation Firetower Cloud says was never subscribed was \
         admitted. That is the hole: press through step 1, close the tab, \
         use the product for ever"
    );
    assert_eq!(
        stub.asked_count(),
        1,
        "the far side was not asked about an organisation with no \
         confirmation on record, so the answer came from nowhere"
    );
    assert_eq!(
        fixture.confirmation(&theirs).await,
        None,
        "a refusal wrote a confirmation, which would admit the next request"
    );
}

/// **Somebody who paid and closed the tab is let in, and remembered.**
///
/// The one failure worse than the hole: a customer whose card has been
/// charged meeting a paywall. It happens when the browser never gets as far
/// as `POST .../subscription` — the tab was closed on the way back from the
/// payment page — so this installation has no confirmation for an
/// organisation that is, in fact, paying.
#[tokio::test]
async fn an_organisation_that_paid_unnoticed_is_admitted_and_remembered() {
    let fixture = fixture().await;
    let stub = CloudStub::answering(LIVE).await;
    let theirs = fixture.an_organisation("org_paid_quietly").await;
    let paywall = fixture.paywall(Some(stub.selling.clone()));

    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Allowed,
        "an organisation Firetower Cloud says holds a live subscription was \
         refused. Somebody has been charged and is looking at a paywall"
    );
    assert!(
        fixture.confirmation(&theirs).await.is_some(),
        "the answer was not written down, so every request from this \
         customer is another call to Firetower Cloud for ever"
    );
}

// ── 4. a paid organisation, and what an outage does to it ──────────────────

/// **A fresh confirmation admits without asking anything.**
///
/// This is the hot path for every paying customer on every request, and the
/// assertion that matters is the second one: nothing left this process. The
/// cloud here is a stub that would answer *never subscribed* if it were
/// asked, so a build that asked would both refuse the customer and be caught.
#[tokio::test]
async fn a_confirmed_organisation_is_admitted_without_a_network_call() {
    let fixture = fixture().await;
    let stub = CloudStub::answering(NEVER_SUBSCRIBED).await;
    let theirs = fixture.an_organisation("org_paying").await;
    fixture
        .confirmed_ago(&theirs, chrono::Duration::minutes(1))
        .await;

    let paywall = fixture.paywall(Some(stub.selling.clone()));
    for _ in 0..3 {
        assert_eq!(
            paywall.admits(&theirs).await.expect("an answer"),
            Admission::Allowed,
            "a customer with a confirmed subscription was refused"
        );
    }
    assert_eq!(
        stub.asked_count(),
        0,
        "Firetower Cloud was asked about an organisation already confirmed \
         paid. That is a network hop on the hot path, and an outage there \
         would lock out every paying customer on the installation"
    );
}

/// **An outage cannot lock out a customer whose payment we have seen** —
/// even once the confirmation has gone stale.
///
/// This is the open half of the fail-open/fail-closed decision, and it is the
/// reason the decision is made per organisation rather than once. The
/// confirmation is older than `CONFIRMED_FOR`, so it is re-asked; the far
/// side is down, so the question has no answer; and what stands is what this
/// installation already knew.
#[tokio::test]
async fn an_outage_does_not_lock_out_an_organisation_that_has_paid() {
    let fixture = fixture().await;
    let theirs = fixture.an_organisation("org_long_paying").await;
    let stale = CONFIRMED_FOR + chrono::Duration::hours(1);
    fixture.confirmed_ago(&theirs, stale).await;

    let paywall = fixture.paywall(Some(unreachable()));
    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Allowed,
        "a Firetower Cloud outage refused a paying customer. The whole \
         reason the answer is cached here is that this must not happen"
    );

    // And the confirmation is still there to stand on next time. An outage
    // that cleared it would lock the customer out on the following request,
    // which is the same incident one tick later.
    assert!(
        fixture.confirmation(&theirs).await.is_some(),
        "an unanswered question cleared a confirmation somebody paid for"
    );
}

// ── 5. the latch that is not a latch ───────────────────────────────────────

/// **A subscription that has ended closes the gate again.**
///
/// The hazard a boolean would have: a one-way latch turns *cancel your plan*
/// into free Firetower for ever, and the billing page is about to put a
/// one-click cancel in front of every customer.
///
/// The cancelled body deliberately still carries `stripeSubscriptionId` —
/// the far side keeps one row per organisation with no history — so a build
/// that tested only the id would pass the first half of this and fail the
/// second.
///
/// **The refresh runs behind the request**, so the first call is admitted on
/// a confirmation that was still the best thing known, and it is the *next*
/// one that is refused. That is the intended behaviour rather than a
/// tolerance: the alternative is a paying customer waiting on a network call
/// once every `CONFIRMED_FOR`.
#[tokio::test]
async fn a_cancelled_subscription_clears_the_confirmation() {
    let fixture = fixture().await;
    let stub = CloudStub::answering(CANCELLED).await;
    let theirs = fixture.an_organisation("org_cancelled").await;
    fixture
        .confirmed_ago(&theirs, CONFIRMED_FOR + chrono::Duration::hours(1))
        .await;

    let paywall = fixture.paywall(Some(stub.selling.clone()));
    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Allowed,
        "the request that triggers the re-ask is admitted on what was known \
         at the time"
    );

    // The refresh is a spawned task. Wait for what it writes rather than for
    // a duration: a sleep long enough to be reliable is long enough to be
    // slow, and this is the assertion the whole test exists for.
    let cleared = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if fixture.confirmation(&theirs).await.is_none() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(
        cleared.is_ok(),
        "Firetower Cloud said this subscription was cancelled and the \
         confirmation is still there. That is a one-way latch, and a \
         one-way latch means cancelling a plan buys somebody free Firetower \
         for ever"
    );

    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Unpaid,
        "the confirmation was cleared and the next request was admitted \
         anyway"
    );
}

/// The predicate on its own, over the statuses the provider actually uses.
///
/// **`canceled` and nothing else**, which is the line between this ticket and
/// #31. A failing payment is not an ended subscription: it has a retry
/// window and a `suspended` state of its own, and cutting somebody off during
/// the days the provider is still trying their card is a decision nobody has
/// made.
#[test]
fn only_a_cancelled_subscription_reads_as_unsubscribed() {
    let subscription = |id: Option<&str>, status: &str| Subscription {
        org_id: "o_x".into(),
        stripe_subscription_id: id.map(str::to_string),
        plan: "team".into(),
        seats: 3,
        price_cents_per_seat: 2500,
        monthly_cents: 7500,
        currency: "USD".into(),
        status: status.into(),
        // Neither is read by `subscribed`, which is the point of naming them:
        // the renewal date and whether it renews are what the Billing pane
        // draws, and the paywall decides nothing from either.
        current_period_end: None,
        cancel_at_period_end: None,
    };

    assert!(
        !subscribed(&subscription(None, "incomplete")),
        "an organisation that intended to buy and never did reads as \
         subscribed, which is the hole this gate closes"
    );
    assert!(
        !subscribed(&subscription(Some("sub_1"), CANCELED)),
        "a cancelled subscription reads as live. The far side keeps the id \
         on the row for ever, so the status is the only thing that says it \
         ended"
    );

    assert!(
        subscribed(&subscription(Some("sub_1"), "active")),
        "the control: somebody paying is subscribed"
    );
    for lapsing in ["past_due", "unpaid", "incomplete_expired", "trialing"] {
        assert!(
            subscribed(&subscription(Some("sub_1"), lapsing)),
            "{lapsing} was treated as an ended subscription. That is ticket \
             #31's story — a retry window, a dispute, a suspended state — \
             and cutting the customer off here pre-empts a decision nobody \
             has made"
        );
    }
}

// ── 6. what an unpaid organisation costs Firetower Cloud ───────────────────

/// **A refused organisation does not turn into a load generator.**
///
/// Every request from an unpaid organisation is refused, and without a budget
/// every one of them would be a fresh call to Firetower Cloud — each waiting
/// out `billing::cloud::PATIENCE` first. A tab left reloading on the paywall
/// would be a denial of service pointed at the service that takes the money.
#[tokio::test]
async fn an_unpaid_organisation_is_not_asked_about_on_every_request() {
    let fixture = fixture().await;
    let stub = CloudStub::answering(NEVER_SUBSCRIBED).await;
    let theirs = fixture.an_organisation("org_reloading").await;
    let paywall = fixture.paywall(Some(stub.selling.clone()));

    for _ in 0..5 {
        assert_eq!(
            paywall.admits(&theirs).await.expect("an answer"),
            Admission::Unpaid,
            "the budget admitted somebody instead of refusing them, which is \
             the one thing it must never buy"
        );
    }
    assert_eq!(
        stub.asked_count(),
        1,
        "five refused requests made more than one call to Firetower Cloud"
    );
}

// ── 7. Firetower Cloud saying "ask again" ──────────────────────────────────

/// **An invalidation closes the gate on a confirmation that was in force.**
///
/// The ticket. Without this, a cancelled organisation goes on working for up
/// to `CONFIRMED_FOR` — six hours — and the owner watched exactly that: his
/// machines destroyed within five minutes and his organisation still fully
/// usable.
///
/// **The first half is the part that makes this test worth anything.** An
/// invalidation test is the easiest kind to write green by accident, because
/// *a cache that was never populated* and *a cache that was correctly
/// dropped* look identical at the end. So the confirmation is proved to be
/// there **and in force** before anything is invalidated: the organisation is
/// admitted, and the stub records that nothing was asked to admit it. A build
/// where `ask_again` did nothing at all fails the second half while this one
/// still passes, which is the mutation this is held to.
#[tokio::test]
async fn an_invalidation_closes_the_gate_on_a_cancelled_organisation() {
    let fixture = fixture().await;
    let stub = CloudStub::answering(CANCELLED).await;
    let theirs = fixture.an_organisation("org_cancelled_push").await;
    // Fresh, so every branch below would admit on it for another six hours.
    fixture
        .confirmed_ago(&theirs, chrono::Duration::minutes(1))
        .await;

    let paywall = fixture.paywall(Some(stub.selling.clone()));

    // **The confirmation is there and it is doing the work.** Admitted, and
    // admitted without asking anybody — which is what "in force" means here
    // and is the thing the invalidation has to overcome.
    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Allowed,
        "the organisation was not admitted before the invalidation, so this \
         test is about to prove nothing"
    );
    assert_eq!(
        stub.asked_count(),
        0,
        "the fresh confirmation was not being used — Firetower Cloud was \
         asked anyway — so what follows would be measuring the ordinary \
         re-ask rather than the invalidation"
    );
    assert!(
        fixture.confirmation(&theirs).await.is_some(),
        "there is no confirmation to invalidate, so a cleared column \
         afterwards would mean nothing"
    );

    paywall.ask_again(&theirs).await;

    assert_eq!(
        stub.asked_count(),
        1,
        "an invalidation asked Firetower Cloud nothing. The confirmation on \
         record is six hours stale by construction and nothing else is going \
         to go and look"
    );
    assert_eq!(
        fixture.confirmation(&theirs).await,
        None,
        "Firetower Cloud said this subscription was cancelled and the \
         confirmation is still on record. The organisation keeps working for \
         the rest of the six hours, which is the bug"
    );
    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Unpaid,
        "the confirmation was cleared and the next request was admitted \
         anyway"
    );
}

/// **An invalidation that cannot reach Firetower Cloud changes nothing**, and
/// a paying customer notices neither.
///
/// The rule the module header states as a rule: this is a promptness
/// optimisation, not a correctness mechanism. A dropped call, a Firetower
/// Cloud mid-restart, or a self-hoster with nothing to be told by must all
/// degrade to *exactly* today's behaviour — which is the confirmation
/// standing until `CONFIRMED_FOR` expires it.
///
/// **The hazard this is really about** is the shape this feature is most
/// likely to be written in: clearing the column first and asking afterwards.
/// That version passes every test above, and then locks a paying customer out
/// the first time Firetower Cloud is unreachable for a second — because a
/// cleared column is the fail-*closed* side of the table in the module
/// header. Here the far side is genuinely unreachable and the customer is
/// still in.
#[tokio::test]
async fn an_invalidation_that_cannot_be_answered_leaves_a_paying_customer_alone() {
    let fixture = fixture().await;
    let theirs = fixture
        .an_organisation("org_paying_through_an_outage")
        .await;
    fixture
        .confirmed_ago(&theirs, chrono::Duration::minutes(1))
        .await;
    let before = fixture.confirmation(&theirs).await;

    let paywall = fixture.paywall(Some(unreachable()));
    paywall.ask_again(&theirs).await;

    assert_eq!(
        fixture.confirmation(&theirs).await,
        before,
        "an invalidation that could not be answered moved the confirmation. \
         Whatever it wrote, it was not something Firetower Cloud said — and \
         clearing it here is a paying customer locked out by a bad second on \
         somebody else's network"
    );
    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Allowed,
        "a customer who has paid was refused because an invalidation arrived \
         during an outage. Nothing may become less correct because this \
         endpoint exists"
    );
}

/// **A self-hosted installation has nothing to invalidate and goes nowhere
/// looking.**
///
/// The hardest standing constraint on this seam, asserted the way
/// `a_deployment_that_sells_nothing_asks_nothing` asserts it: the database is
/// a pool pointed at a closed port, so an `ask_again` that reached for one
/// would fail rather than quietly do nothing.
///
/// There is no route to call this from on such a deployment either —
/// `api::router_for` merges `selling::router()` only with a `Selling`, and
/// `auth::require`'s exemption is conditioned on the same `Option` — and
/// `api::selling::tests` holds both. This is the layer under them.
#[tokio::test]
async fn a_self_hosted_installation_has_nothing_to_ask_again() {
    let org = Org::resolved("org_nobody_asked_about");

    let raw = || {
        sqlx::postgres::PgPool::connect_lazy("postgres://nobody@127.0.0.1:1/nothing")
            .expect("a pool that connects to nothing until it is used")
    };
    let nowhere = || crate::db::Pool::over(raw(), crate::db::pool::Settings::chosen());
    let no_database = || crate::db::Db::adopt(raw());

    for (what, paywall) in [
        ("nothing_is_sold", Paywall::nothing_is_sold()),
        ("default", Paywall::default()),
        (
            "selling(None)",
            Paywall::selling(None, Accounts::new(nowhere()), no_database()),
        ),
    ] {
        // Nothing to assert but that it returns: a build that queried or
        // called out would panic on the pool, and a build that panicked on
        // the `None` would fail here too.
        paywall.ask_again(&org).await;
        assert!(
            !paywall.sells_organisations(),
            "{what} reports that it sells organisations"
        );
    }
}

/// **A cure is as prompt as a cancellation**, which is the half that stops
/// this being a one-way door.
///
/// `invoice.payment_succeeded` invalidates for the same reason
/// `customer.subscription.deleted` does. Without this test the feature could
/// ship as *invalidate only when access should be taken away*, which is the
/// version somebody writes when the ticket is called "a cancellation should
/// take effect now" — and the customer it strands is one who has just paid
/// and is still being refused.
///
/// The organisation starts in the refused state with **no confirmation at
/// all**, which is where a cancelled organisation is left by the test above,
/// and the invalidation is what lets it back in.
#[tokio::test]
async fn an_invalidation_lets_an_organisation_back_in_when_it_pays() {
    let fixture = fixture().await;
    let stub = CloudStub::answering(LIVE).await;
    let theirs = fixture.an_organisation("org_paid_again").await;

    let paywall = fixture.paywall(Some(stub.selling.clone()));
    assert_eq!(
        fixture.confirmation(&theirs).await,
        None,
        "the organisation has a confirmation before it has paid for anything"
    );

    paywall.ask_again(&theirs).await;

    assert!(
        fixture.confirmation(&theirs).await.is_some(),
        "Firetower Cloud says this organisation holds a live subscription \
         and the invalidation wrote nothing down. A door that only ever \
         takes access away leaves somebody who has just paid outside it"
    );
    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Allowed,
        "somebody who has paid is still refused after the invalidation that \
         was supposed to be their way back in"
    );
}

/// **A failed payment re-asks and the answer is still *live*.** Written down
/// because it is the thing most likely to be misread as a bug.
///
/// `invoice.payment_failed` invalidates, so the question is asked again
/// promptly — and `subscribed` answers `unpaid` the way
/// `only_a_cancelled_subscription_reads_as_unsubscribed` says it does, so the
/// organisation stays admitted and its confirmation is **refreshed**. The
/// invalidation did not fail: the policy is that a payment that is failing is
/// not a subscription that has ended, it has a retry window and a dispute
/// behind it, and nobody has decided otherwise.
///
/// Invalidation makes the control plane ask again. What it hears is a
/// different decision, in a different module, and this is where the two are
/// written down together so that changing one is visibly not changing the
/// other.
#[tokio::test]
async fn an_invalidation_on_a_failed_payment_re_asks_and_the_answer_is_still_live() {
    const UNPAID: &str = r#"{"orgId":"o_x","stripeSubscriptionId":"sub_live","plan":"team",
        "seats":3,"priceCentsPerSeat":2500,"monthlyCents":7500,"currency":"USD","status":"unpaid"}"#;

    let fixture = fixture().await;
    let stub = CloudStub::answering(UNPAID).await;
    let theirs = fixture.an_organisation("org_card_expired").await;
    fixture
        .confirmed_ago(&theirs, chrono::Duration::hours(5))
        .await;
    let before = fixture.confirmation(&theirs).await.expect("a confirmation");

    let paywall = fixture.paywall(Some(stub.selling.clone()));
    paywall.ask_again(&theirs).await;

    assert_eq!(
        stub.asked_count(),
        1,
        "a failed payment asked Firetower Cloud nothing, so the day `unpaid` \
         stops reading as live this would go on being six hours late"
    );
    let after = fixture.confirmation(&theirs).await.expect("a confirmation");
    assert!(
        after > before,
        "the confirmation was not refreshed, so `unpaid` has somehow been \
         read as an ending — which is #31's decision and not this one's"
    );
    assert_eq!(
        paywall.admits(&theirs).await.expect("an answer"),
        Admission::Allowed,
        "a customer whose card failed one attempt was cut off. The provider \
         is still retrying and there is a dispute window behind it; nobody \
         has decided to end that here"
    );
}

// ── 6. what the gate says, on both doors ──────────────────────────────────

/// **The browser and the agent say the same thing about the same state.**
///
/// There are two refusals because there are two readers — a client that
/// already holds the `SubscriptionRequired` code and draws the buy flow, and
/// an agent that gets one sentence and nothing else. What they must not be
/// is two different accounts of one organisation: somebody reading a screen
/// and an agent's relay of the same refusal in the same minute should not
/// have to work out which is right.
///
/// So the agent's opens with the browser's, verbatim, and this is the thing
/// that keeps it there. Both constants are editable in one file and the note
/// on each says they agree; a note is not a check, and this is the check.
#[test]
fn the_two_refusals_say_the_same_thing_about_the_same_state() {
    assert!(
        copy::NO_TOOL_WHILE_UNPAID.starts_with(copy::NOT_SUBSCRIBED),
        "the agent is told {:?} and the browser {:?}, which is one gate giving \
         a customer two accounts of one organisation",
        copy::NO_TOOL_WHILE_UNPAID,
        copy::NOT_SUBSCRIBED
    );

    // And the agent's carries the two things the browser's does not have to:
    // the scope, because an agent told only that one tool failed will try the
    // other twenty-four, and the remedy, because there is no screen behind
    // this one to explain itself.
    assert!(
        copy::NO_TOOL_WHILE_UNPAID.contains("No Firetower tool will run"),
        "the agent is not told the refusal covers every tool: {:?}",
        copy::NO_TOOL_WHILE_UNPAID
    );
    assert!(
        copy::NO_TOOL_WHILE_UNPAID.contains("administrator subscribes"),
        "the agent is told what is wrong and not what ends it, so it has \
         nothing to relay: {:?}",
        copy::NO_TOOL_WHILE_UNPAID
    );

    // **And it is neither of the refusals it sits beside on that door.** An
    // agent relaying *your session is gone* to somebody whose session is
    // fine sends them looking for a fault that is not there.
    for other in [
        "the session that asked no longer exists",
        "the machine this session runs on is no longer in the fleet",
    ] {
        assert!(
            !copy::NO_TOOL_WHILE_UNPAID.contains(other),
            "the paywall's refusal reads as {other:?}"
        );
    }
}

/// **And so does the clock, which is the third door.**
///
/// A separate test rather than a third arm on the one above, for the rule
/// this repository keeps paying for: two assertions no single mutation can
/// tell apart are one assertion written twice. Editing
/// `NO_SCHEDULE_WHILE_UNPAID` must redden this and not its neighbour, and
/// editing `NO_TOOL_WHILE_UNPAID` the other way round.
///
/// The reader here is the quietest of the three: somebody opening the
/// Schedules screen later and finding a row where a run should have been.
/// They get no code and no buy flow drawn over them, so the sentence carries
/// the scope and the remedy exactly as the agent's does.
#[test]
fn the_clocks_refusal_opens_with_the_browsers_and_says_what_ends_it() {
    assert!(
        copy::NO_SCHEDULE_WHILE_UNPAID.starts_with(copy::NOT_SUBSCRIBED),
        "a run's history line says {:?} and the browser {:?}, which is one \
         gate giving a customer two accounts of one organisation",
        copy::NO_SCHEDULE_WHILE_UNPAID,
        copy::NOT_SUBSCRIBED
    );

    // The scope, because somebody reading one row would otherwise wait for
    // tomorrow's run, which is the same refusal.
    assert!(
        copy::NO_SCHEDULE_WHILE_UNPAID.contains("No schedule will run"),
        "the line does not say the refusal covers every schedule: {:?}",
        copy::NO_SCHEDULE_WHILE_UNPAID
    );
    // And the remedy, with the role that can act — `Me::must_subscribe`
    // routes `admin` to the buy flow and nobody else.
    assert!(
        copy::NO_SCHEDULE_WHILE_UNPAID.contains("administrator subscribes"),
        "the line says what is wrong and not what ends it: {:?}",
        copy::NO_SCHEDULE_WHILE_UNPAID
    );

    // **It is about schedules and not about tools**, which is the one thing
    // that distinguishes it from the sentence next to it. Without this, the
    // whole constant could be replaced by `NO_TOOL_WHILE_UNPAID` and every
    // assertion above would still hold while a customer read that no
    // Firetower *tool* would run, on a screen with no tools on it.
    assert_ne!(
        copy::NO_SCHEDULE_WHILE_UNPAID,
        copy::NO_TOOL_WHILE_UNPAID,
        "the clock and the agent are giving one reader the other's sentence"
    );
    assert!(
        !copy::NO_SCHEDULE_WHILE_UNPAID.contains("Firetower tool"),
        "a schedule's history line talks about tools: {:?}",
        copy::NO_SCHEDULE_WHILE_UNPAID
    );
}
