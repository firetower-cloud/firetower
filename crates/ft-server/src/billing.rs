//! Where somebody pays for an organisation, and whether this deployment
//! sells them at all.
//!
//! **One variable decides three things**, and that is the decision rather
//! than an economy. [`URL_ENV`] turns on the signup line under the password
//! form, the *Set one up* control on the no-organisation door, and the
//! Billing row in settings. Three separate switches would be three ways into
//! a deployment nobody designed: signup offered where nothing can be bought,
//! a control that leads nowhere, a Billing row for a deployment that takes no
//! money. If they ever have to come apart, they come apart then, with a
//! reason.
//!
//! **A self-hosted Firetower sets none of this** and is the Firetower it was
//! before this module existed: no signup line, no door that offers to sell
//! anything, and `/bootstrap` answering `billingUrl: null`. That is the
//! default, so an installation that upgrades into this release cannot acquire
//! a signup page by standing still.
//!
//! ## Why it is the environment's and not a setting
//!
//! [`crate::provisioning`] argues this whole, one door along, and the
//! argument carries unchanged: `settings` is a table the product writes from
//! a tenant-facing handler, so an operator's decision kept there is one
//! `INSERT` away from a customer. An operator's decision belongs where the
//! operator is.
//!
//! ## What this is not
//!
//! **Not a credential.** The URL is where a person is sent in their own
//! browser; it is as public as a link on a marketing page, which is what it
//! is. That is why it may be on `/bootstrap` while
//! [`crate::provisioning::Provisioning::is_on`] deliberately may not — one is
//! an address, the other is the existence of a secret worth guessing at.
//!
//! **Not a way to create an organisation.** Nothing in this crate calls the
//! address. The control plane hands the person to it and the money comes back
//! through `POST /api/v1/organizations/for-existing-account`, which is behind
//! the provisioning credential. `provisioning` rejected letting a tenant mint
//! tenants, and this must not reintroduce it by the back door.

use crate::auth::policy::{self, Way};
use anyhow::{bail, Result};
use std::sync::Arc;

pub mod cloud;
pub mod copy;
pub mod paywall;
pub mod seats;

/// Where a person goes to pay for an organisation.
///
/// Unset is the default and means this deployment sells nothing.
pub const URL_ENV: &str = "FIRETOWER_BILLING_URL";

/// How long a plan keeps a customer's analytics data, in days.
///
/// **Six months, and three places have to say so.** The signup card draws
/// *Analytics data retention · 6 months*, `plans.retention_days` is 180 on
/// Team in the backend, and this is what bounds every read of
/// `consumption_events` here. Change one and the other two are wrong with
/// nothing failing to say so.
///
/// **Held here rather than read, which is the same known limitation the seat
/// price has.** `GET /v1/plans` is Firetower Cloud's and no Firetower route
/// proxies it, so there is nothing on this side to read — the client holds
/// the figure in `TEAM.retentionDays` for exactly that reason. The follow-on
/// ticket is a plans proxy, and when it lands all three read the catalogue.
///
/// **It names `consumption_events` and nothing else.** That table is built to
/// be *kept after everything that produced it is gone*, which is the one
/// long-lived thing a window can honestly bound. A conversation is not: see
/// [`crate::reclaim`], which takes a workspace within a minute of its last
/// session ending and takes the conversation with it. That is why the row on
/// the card says *analytics data* and must never say *history*.
pub const RETENTION_DAYS: i64 = 180;

/// Whether this deployment sells organisations, and where.
#[derive(Clone, Default)]
pub struct Billing {
    where_to: Option<Arc<str>>,
}

impl Billing {
    /// Read the address from the environment, and refuse a deployment that
    /// could not finish what it is about to offer.
    ///
    /// Called from `run` beside [`crate::auth::load`] and
    /// [`crate::provisioning::Provisioning::load`], **after** the first of
    /// them, because the refusal below is about the two settings together.
    pub fn load(allowed: Option<&[Way]>, can_sell: bool) -> Result<Self> {
        Self::from_env(std::env::var(URL_ENV).ok(), allowed, can_sell)
    }

    /// The same, apart from reading the environment.
    ///
    /// Split out for `auth::from_env`'s reason: `set_var` is process-global
    /// and would race every test running beside it.
    pub(crate) fn from_env(
        value: Option<String>,
        allowed: Option<&[Way]>,
        can_sell: bool,
    ) -> Result<Self> {
        let Some(url) = value
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        else {
            return Ok(Self { where_to: None });
        };

        // **An address a browser can open, checked here rather than found by
        // the first customer.** What this draws is an anchor somebody
        // presses; a value that is not an absolute `http(s)` URL is a
        // control that goes nowhere, and the person who set the variable is
        // the person reading this.
        //
        // `javascript:` and `data:` are the two that would be worse than
        // useless — the client opens this in the browser, so a scheme that
        // executes would be script the operator wrote travelling as
        // configuration. Allowing exactly two schemes is the one-good-thing
        // form of that check rather than a list of the bad ones.
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            bail!("{}", copy::not_an_address(&url));
        }

        // **The trap this whole function exists for.**
        //
        // `FIRETOWER_AUTH_METHODS` is a hard ceiling, and an allowlist
        // written before `code+password` existed does not name it. A
        // deployment in that state comes up, draws the signup line, takes an
        // address, creates the account — and then `POST /auth/first-signin`
        // answers *this Firetower doesn't set up accounts with a code*,
        // which is a dead end at the one step a stranger cannot work around.
        // It has happened in production once already.
        //
        // Refused at boot rather than warned about, on
        // `policy::allowed_from_env`'s line and not `locked_out`'s: a relay
        // that is not configured yet can start working without a new binary,
        // and an allowlist cannot. Nothing is waiting to come right.
        //
        // **Only the ceiling is checked here**, deliberately. Whether the
        // administrator permits the way, and whether a relay has been
        // proved, are facts in the database that change without a restart —
        // so they belong to `signup_is_offered`, which asks them per request
        // and answers a sentence somebody can act on.
        //
        // **It names a shape rather than a way, and it used to name
        // `code+password`.** `Way::Code` is a second way a stranger can
        // walk from an address alone, and a cloud deployment allowlisting
        // `code,google` would have been refused at boot by a check written
        // when there was only one. `Way::a_stranger_can_walk` is the
        // question both of them answer.
        if let Some(allowed) = allowed {
            if !allowed.iter().any(|w| w.a_stranger_can_walk()) {
                bail!("{}", copy::signup_has_no_door(allowed));
            }
        }

        // **The third thing this variable decides, and the one that was
        // missing.** It draws the flow; `billing::cloud` is what the flow
        // calls. With this set and that unconfigured, the routes are not
        // mounted and step 1 is a 404 — a signup that dead-ends at the first
        // thing somebody presses, which is `signup_has_no_door`'s incident
        // one door along.
        //
        // The pair comes apart here with a reason, as the module note says
        // it may: this is not a third switch for the same decision, it is
        // *where the money is taken* against *whether any is*.
        if !can_sell {
            bail!("{}", copy::nowhere_to_sell());
        }

        Ok(Self {
            where_to: Some(Arc::from(url.as_str())),
        })
    }

    /// A deployment whose operator set an address. For tests.
    #[cfg(test)]
    pub(crate) fn at(url: &str) -> Self {
        Self {
            where_to: Some(Arc::from(url)),
        }
    }

    /// Where somebody pays, or `None` where nothing is sold.
    ///
    /// What `/bootstrap` answers as `billingUrl`, and the one thing the
    /// clients read to decide whether any of this exists.
    pub fn url(&self) -> Option<&str> {
        self.where_to.as_deref()
    }

    /// Whether this deployment sells organisations at all.
    ///
    /// **This is what gates signup**, and it is the same answer as
    /// [`Self::url`] being `Some` on purpose — see the module header on why
    /// there is one variable rather than three.
    pub fn is_on(&self) -> bool {
        self.where_to.is_some()
    }

    /// How long this deployment keeps analytics data, or `None` for as long
    /// as it has.
    ///
    /// **A retention window is a thing a plan has**, and a deployment that
    /// sells no plans has none. Almost every Firetower installation is
    /// self-hosted and sells nothing, so almost every one of them answers
    /// `None` and goes on showing every row it has ever written — which is
    /// what it does today and what it must go on doing. A window shortening
    /// somebody's analytics to honour a plan they are not on would be the
    /// regression this whole flow is kept behind one variable to avoid.
    ///
    /// The fourth thing [`URL_ENV`] decides, and it comes apart from the
    /// other three the day `GET /v1/plans` is proxied and the catalogue can
    /// say — see [`RETENTION_DAYS`].
    pub fn retention_days(&self) -> Option<i64> {
        self.is_on().then_some(RETENTION_DAYS)
    }
}

impl std::fmt::Debug for Billing {
    /// The address, which is not a secret — see the module header.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Billing")
            .field("at", &self.where_to)
            .finish()
    }
}

/// The ways, named, for a refusal an operator has to act on.
fn names(ways: &[Way]) -> String {
    policy::canonical(ways.iter().copied())
        .iter()
        .map(|w| w.name())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERYTHING: Option<&[Way]> = None;

    #[test]
    fn a_deployment_that_set_nothing_sells_nothing() {
        let off = Billing::from_env(None, EVERYTHING, true).expect("no variable is not an error");
        assert!(!off.is_on());
        assert_eq!(off.url(), None);

        // The control. Without it this would hold just as well for a
        // `from_env` that answered `None` to everything.
        let on = Billing::from_env(Some("https://firetower.com/new".into()), EVERYTHING, true)
            .expect("an address");
        assert!(on.is_on());
        assert_eq!(on.url(), Some("https://firetower.com/new"));
    }

    /// **A deployment that sells nothing keeps everything**, which is the
    /// hardest standing rule this module exists to hold.
    ///
    /// Almost every Firetower installation is self-hosted and sells no
    /// plans. A retention window is a thing a plan has, so those have none —
    /// and a change that shortened their analytics to honour a plan they are
    /// not on would be the regression the whole flow is kept behind one
    /// variable to avoid. `Db::keeping(None)` then adds no predicate at all,
    /// so the statements they run are the statements they ran before.
    ///
    /// Both sides asserted. One alone passes against a build that answers
    /// the same thing to everybody, which is the same green for opposite
    /// reasons.
    #[test]
    fn a_deployment_that_sells_nothing_keeps_everything() {
        let off = Billing::from_env(None, EVERYTHING, true).expect("no variable is not an error");
        assert_eq!(
            off.retention_days(),
            None,
            "a self-hoster was given a window"
        );

        let on = Billing::from_env(Some("https://firetower.com/new".into()), EVERYTHING, true)
            .expect("an address");
        assert_eq!(on.retention_days(), Some(RETENTION_DAYS));
    }

    /// **The card says six months and this is what makes it true.**
    ///
    /// Three places carry the figure — this, `plans.retention_days` on Team
    /// in the backend, and `TEAM.retentionDays` in the desktop client — and
    /// nothing fails when they disagree. The other two cannot be read from
    /// here, so what this pins is the one that can be: the number, and that
    /// it divides into whole months, because the row is rendered through
    /// `keptFor(days)` and a figure that does not would be drawn as
    /// *185 days* under a card that promised six months.
    #[test]
    fn the_window_is_the_six_months_the_card_sells() {
        assert_eq!(RETENTION_DAYS, 180);
        assert_eq!(RETENTION_DAYS % 30, 0, "the card would draw this as days");
        assert_eq!(RETENTION_DAYS / 30, 6);
    }

    /// `Default` and "the variable is unset" are the same deployment.
    ///
    /// `provisioning`'s reason, which a mutation run found there: every
    /// `AppState` fixture in this crate writes `billing: Default::default()`,
    /// and that is only correct while the default is off.
    #[test]
    fn the_default_is_a_deployment_that_set_nothing() {
        assert!(!Billing::default().is_on());
        assert_eq!(Billing::default().url(), None);
    }

    #[test]
    fn a_variable_set_to_nothing_usable_is_off() {
        let blank =
            Billing::from_env(Some("   ".into()), EVERYTHING, true).expect("blank is not error");
        assert!(!blank.is_on());
    }

    /// Trimmed, so a value that came out of a file with a newline on it is
    /// the same address.
    #[test]
    fn surrounding_space_is_not_part_of_the_address() {
        let on = Billing::from_env(
            Some("  https://firetower.com/new\n".into()),
            EVERYTHING,
            true,
        )
        .expect("an address");
        assert_eq!(on.url(), Some("https://firetower.com/new"));
    }

    /// **Two schemes, and nothing else — including the two that execute.**
    ///
    /// Each case is asserted on its own so that a `from_env` which happened
    /// to refuse everything would fail the control above rather than pass
    /// this.
    #[test]
    fn an_address_a_browser_cannot_open_stops_start_up() {
        for value in [
            "firetower.com/new",
            "/new-organisation",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "ftp://firetower.com/new",
        ] {
            let refused = Billing::from_env(Some(value.into()), EVERYTHING, true)
                .expect_err("{value} is not an address a browser opens");
            assert!(
                format!("{refused:#}").contains(URL_ENV),
                "the refusal has to name the variable, or an operator cannot \
                 act on it: {refused:#}"
            );
        }

        for value in ["https://firetower.com/new", "http://localhost:4000/new"] {
            assert!(Billing::from_env(Some(value.into()), EVERYTHING, true)
                .expect("an address a browser opens")
                .is_on());
        }
    }

    /// **The production incident, as a refusal.**
    ///
    /// An allowlist written before `code+password` existed excludes it, and
    /// `FIRETOWER_AUTH_METHODS` is a ceiling the administrator cannot step
    /// outside — so signup would take an address, create the account and then
    /// dead-end at the first-sign-in endpoint.
    #[test]
    fn selling_organisations_without_the_way_in_stops_start_up() {
        let refused = Billing::from_env(
            Some("https://firetower.com/new".into()),
            Some(&[Way::Password, Way::PasswordCode]),
            true,
        )
        .expect_err("an allowlist with no first sign-in in it");
        let said = format!("{refused:#}");
        assert!(
            said.contains(policy::METHODS_ENV) && said.contains(URL_ENV),
            "the refusal has to name both variables, because it is about the \
             pair of them: {said}"
        );
        assert!(
            said.contains(Way::CodeThenPassword.name()),
            "and the way that is missing, by the name the variable takes: {said}"
        );
    }

    /// The same allowlist with the way in it starts.
    ///
    /// **The control on the case above**, and it is not decorative: without
    /// it that assertion holds for a `from_env` that refused every deployment
    /// with an allowlist at all.
    #[test]
    fn an_allowlist_that_names_the_first_sign_in_sells_organisations() {
        let on = Billing::from_env(
            Some("https://firetower.com/new".into()),
            Some(&[Way::Password, Way::CodeThenPassword]),
            true,
        )
        .expect("a deployment that can finish a signup");
        assert!(on.is_on());
    }

    /// **No allowlist is every way**, which includes this one.
    ///
    /// `policy::allowed_from_env` answers `None` for a variable nobody set,
    /// and `None` means *all of them* rather than *none of them*. A check
    /// that read it the other way round would refuse to start every
    /// deployment that configures a billing URL and nothing else — which is
    /// the ordinary cloud deployment.
    #[test]
    fn a_deployment_that_names_no_ways_in_permits_the_first_sign_in() {
        assert!(
            Billing::from_env(Some("https://firetower.com/new".into()), None, true)
                .expect("no allowlist is every way")
                .is_on()
        );
    }

    /// **A deployment that offers to sell with nowhere to sell stops
    /// start-up.**
    ///
    /// The third thing `FIRETOWER_BILLING_URL` decides, and the one that was
    /// missing: it draws the flow, and `billing::cloud` is what the flow
    /// calls. With this set and that unconfigured, every step past the first
    /// screen is a 404 — a signup that dead-ends at the first thing somebody
    /// presses, which is the incident `signup_has_no_door` exists for, one
    /// door along.
    #[test]
    fn selling_organisations_with_nowhere_to_sell_them_stops_start_up() {
        let refused =
            Billing::from_env(Some("https://firetower.com/new".into()), EVERYTHING, false)
                .expect_err("a deployment with no Firetower Cloud to sell through");
        let said = format!("{refused:#}");
        for named in [URL_ENV, cloud::URL_ENV, cloud::TOKEN_ENV] {
            assert!(
                said.contains(named),
                "the refusal has to name {named}, or an operator cannot act \
                 on it: {said}"
            );
        }
    }

    /// The control, and it is not decorative: without it the assertion above
    /// holds for a `from_env` that refused every deployment with a billing
    /// URL at all.
    #[test]
    fn a_deployment_with_somewhere_to_sell_starts() {
        assert!(
            Billing::from_env(Some("https://firetower.com/new".into()), EVERYTHING, true)
                .expect("a deployment that can finish what it offers")
                .is_on()
        );
    }

    /// **A self-hoster is never refused over this**, which is the hardest
    /// rule in the brief.
    ///
    /// They set none of the three. The check is about the pair, and with no
    /// billing URL there is nothing offered that could dead-end.
    #[test]
    fn a_self_hosted_deployment_is_not_refused_for_having_nowhere_to_sell() {
        let off = Billing::from_env(None, EVERYTHING, false)
            .expect("a self-hosted deployment is not about to sell anything");
        assert!(!off.is_on());
        assert_eq!(off.url(), None);
    }

    /// A deployment that sells nothing is never refused over its allowlist.
    ///
    /// The check is about the pair; with no billing URL there is no signup to
    /// dead-end, and a self-hosted Firetower with
    /// `FIRETOWER_AUTH_METHODS=password` must go on starting.
    #[test]
    fn a_self_hosted_allowlist_is_not_refused() {
        let off = Billing::from_env(None, Some(&[Way::Password]), true)
            .expect("a self-hosted deployment is not about to sell anything");
        assert!(!off.is_on());
    }
}
