//! Who may create an organisation on this deployment.
//!
//! **The question slice E turns on, answered here and nowhere else.** Three
//! answers were on the table and the reasoning for the one taken is below,
//! because a reader a year from now will want the argument rather than the
//! line of code.
//!
//! ## An administrator of an existing organisation — rejected
//!
//! It makes every tenant able to mint tenants. There is no quota in this
//! product and nothing in the schema to hang one on, so one customer
//! creating a thousand organisations is a supported sequence of requests —
//! each one a `principals` row, an everyone team, a shared directory and a
//! row in `session_numbers`, written by somebody paying for one seat. The
//! answer to *what stops them* would have to be a limit invented in this
//! ticket and enforced nowhere else.
//!
//! It is also the wrong **shape**. On a hosted deployment the first
//! organisation is a customer, not the operator; that is the distinction
//! `installation_id` was added to make, and handing the first customer the
//! power to create the rest undoes it.
//!
//! ## An installation setting, off by default — rejected on its own
//!
//! Right instinct, wrong storage. `settings` is a table the product writes:
//! `api::telemetry::set_telemetry_settings` reaches
//! `Accounts::set_deployment_setting` from a request made by an
//! organisation's administrator. Nothing today writes a key that would permit
//! this, so it is not an escalation path as it stands — but it makes the
//! boundary one `INSERT` away from a tenant-facing handler, for ever, and
//! `auth::policy`'s own documentation already settled the general question:
//!
//! > The effective policy is the **intersection** […] A floor folded into
//! > storage would survive a restart that removed it from the environment,
//! > which is the failure this ordering exists to prevent.
//!
//! An operator's decision belongs where the operator is, which is the
//! environment.
//!
//! ## A deployment-level credential from the environment — taken
//!
//! [`TOKEN_ENV`] is **both halves at once**: setting it permits organisation
//! creation at all, and its value is the credential. So there is one thing to
//! get right rather than a switch and a secret that can disagree, and the
//! default — the variable unset — is a deployment where this endpoint creates
//! nothing for anybody. An installation that upgrades into this release
//! cannot be given a second organisation by anyone until its operator acts.
//!
//! The precedent is `FIRETOWER_AUTH_METHODS`, which `auth::policy` describes
//! as *"the operator's allowlist […] What whoever runs the container
//! permits"*, read once before the database is open.
//!
//! ## What it deliberately is not
//!
//! **Not a way in.** It opens no session, names no person and reaches no
//! organisation's rows. A request carrying it can do exactly one thing:
//! create an organisation and the account that administers it. It is
//! therefore not a [`crate::auth::Way`] and
//! `FIRETOWER_AUTH_METHODS` says nothing about it — the same reasoning
//! `auth` applies to a trusted proxy, one door along.
//!
//! **Not an identity.** There is nobody behind it, so nothing it creates can
//! be attributed to an account. `tracing::info!` on the creation is the whole
//! of the audit trail, and that is written down rather than implied: an
//! `organizations.created_by` would need a `users` row to point at and the
//! caller has none.

pub mod copy;

use anyhow::{bail, Result};
use axum::http::HeaderMap;
use sha2::{Digest, Sha256};

/// The variable that permits creating an organisation, and is the credential
/// for it.
///
/// Unset is the default and means **off**: nothing a caller can send gets
/// past [`Provisioning::permits`].
pub const TOKEN_ENV: &str = "FIRETOWER_PROVISIONING_TOKEN";

/// The header the credential is presented in.
///
/// Its own header rather than `Authorization`, for a reason that is about the
/// generated clients rather than about taste: both of them attach the session
/// token to `Authorization` in an interceptor, so a client calling this
/// endpoint would send the wrong credential by default and the mistake would
/// read as the token being rejected.
pub const HEADER: &str = "x-firetower-provisioning";

/// The shortest credential this will start with.
///
/// Thirty-two characters of the alphabet `mint_token` uses is about 190 bits.
/// The figure is a floor on *length*, which is the only thing a check can
/// measure — an operator who sets thirty-two copies of `a` has satisfied it
/// and has no credential, which is why the refusal below says *random*.
pub const MINIMUM_TOKEN: usize = 32;

/// Whether this deployment creates organisations, and the credential that
/// does.
///
/// The digest is held rather than the credential, so the value an operator
/// set is not sitting in process memory as a string for the length of the
/// run, and so that [`Provisioning::permits`] compares two fixed-length
/// values and leaks no length.
#[derive(Clone, Default)]
pub struct Provisioning {
    expected: Option<[u8; 32]>,
}

/// What [`Provisioning::permits`] decided.
///
/// Three refusals rather than one boolean, because they are three different
/// sentences **in the log** — an operator debugging a deployment needs to
/// know which of them happened. They are one sentence in the *response*; see
/// [`copy::NEEDS_THE_CREDENTIAL`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permitted {
    /// The credential was presented and is this deployment's.
    Yes,
    /// [`TOKEN_ENV`] is unset, so this deployment creates no organisations.
    NotEnabled,
    /// Absent, empty, or not the credential.
    WrongCredential,
    /// The header arrived more than once.
    ///
    /// `auth::admit`'s reason, in a smaller place: `HeaderMap::get` answers
    /// the *first* value, so a proxy that appends rather than replaces leaves
    /// a caller's value in front of the one something else set. There is
    /// nothing safe to do with two credentials — taking either one is a guess
    /// about a deployment that has already shown it does not behave the way
    /// this code believes.
    Repeated,
}

impl Provisioning {
    /// Read the credential from the environment.
    ///
    /// Called from `run` beside `auth::load`, before the database is open, so
    /// that the refusal below happens before the process has done anything.
    pub fn load() -> Result<Self> {
        Self::from_env(std::env::var(TOKEN_ENV).ok())
    }

    /// The same, apart from reading the environment.
    ///
    /// Split out for `auth::from_env`'s reason: `set_var` is process-global
    /// and would race every test running beside it.
    pub(crate) fn from_env(value: Option<String>) -> Result<Self> {
        let Some(token) = value
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        else {
            return Ok(Self { expected: None });
        };

        // **Refused rather than warned about**, which is the opposite of what
        // `ADMIN_INITIAL_PASSWORD` does with a short value, and the two cases
        // are genuinely different. That password is temporary by
        // construction: the account it opens can do nothing but replace it,
        // so refusing to start over it would be refusing to start over a
        // value that stops mattering a minute later. This credential is
        // permanent, it stands in front of the one endpoint on this
        // deployment that needs no account at all, and nothing about using it
        // retires it.
        if token.chars().count() < MINIMUM_TOKEN {
            bail!("{}", copy::token_is_too_short(token.chars().count()));
        }

        Ok(Self {
            expected: Some(digest(&token)),
        })
    }

    /// A deployment whose operator set this credential. For tests.
    #[cfg(test)]
    pub(crate) fn with_token(token: &str) -> Self {
        Self {
            expected: Some(digest(token)),
        }
    }

    /// Whether this deployment creates organisations at all.
    ///
    /// For the start-up log line, so an operator can see on the boot output
    /// that the variable took effect rather than finding out by calling the
    /// endpoint.
    ///
    /// **Deliberately not on `/bootstrap`.** That response is
    /// unauthenticated — `auth::require` argues its disclosure surface at
    /// length — and telling anybody who can reach the port that this
    /// deployment holds a credential worth guessing at is the thing
    /// [`copy::NEEDS_THE_CREDENTIAL`] exists to avoid. No client screen
    /// creates an organisation, so nothing out there needs the answer.
    pub fn is_on(&self) -> bool {
        self.expected.is_some()
    }

    /// Whether this request may create an organisation.
    pub fn permits(&self, headers: &HeaderMap) -> Permitted {
        let Some(expected) = &self.expected else {
            return Permitted::NotEnabled;
        };
        if headers.get_all(HEADER).iter().count() > 1 {
            return Permitted::Repeated;
        }
        let offered = headers
            .get(HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let Some(offered) = offered else {
            return Permitted::WrongCredential;
        };
        // Both sides are thirty-two bytes, so the comparison is over a fixed
        // length and the credential's own length is not one of the things a
        // caller can measure. `auth::challenge::same` compares the strings
        // themselves and says that its length check leaks — true and
        // harmless there, where both sides are eight digits by construction,
        // and not a trade worth taking here.
        if same(&digest(offered), expected) {
            Permitted::Yes
        } else {
            Permitted::WrongCredential
        }
    }
}

impl std::fmt::Debug for Provisioning {
    /// Never the digest, and never the credential.
    ///
    /// `AppState` derives nothing, but it is one `dbg!` away from somebody's
    /// debugging session and a digest in a log is a digest in a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Provisioning")
            .field("on", &self.is_on())
            .finish()
    }
}

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// Whether two digests are the same, without a branch per byte.
fn same(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offering(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(HEADER, value.parse().expect("a header value"));
        headers
    }

    /// **The default, and the standing standard this ticket is held to.**
    ///
    /// An installation that upgrades into this release has not set the
    /// variable, so there is no credential and nothing a caller sends is the
    /// credential. The control beside it is the enabled case, which has to
    /// pass for the same headers — otherwise this would hold just as well for
    /// a `permits` that refused everybody.
    #[test]
    fn a_deployment_that_set_nothing_creates_no_organisations() {
        let off = Provisioning::from_env(None).expect("no variable is not an error");
        assert!(!off.is_on());
        assert_eq!(off.permits(&HeaderMap::new()), Permitted::NotEnabled);
        assert_eq!(off.permits(&offering("anything")), Permitted::NotEnabled);

        let on = Provisioning::with_token("anything");
        assert!(on.is_on());
        assert_eq!(on.permits(&offering("anything")), Permitted::Yes);
    }

    /// **`Default` and "the variable is unset" are the same deployment**, and
    /// nothing said so until a mutation run noticed.
    ///
    /// Every `AppState` fixture in this crate writes
    /// `provisioning: Default::default()` — which is correct precisely
    /// because the default is off. A `Default` that carried a credential
    /// would quietly turn every one of those into a deployment that creates
    /// organisations, and the test above would not see it: it asks
    /// `from_env(None)`.
    ///
    /// So the two are held to the same answer here, which is the one place
    /// that can notice them parting.
    #[test]
    fn the_default_is_a_deployment_that_set_nothing() {
        let token = "x".repeat(MINIMUM_TOKEN);
        for (what, it) in [
            ("Default::default()", Provisioning::default()),
            (
                "from_env(None)",
                Provisioning::from_env(None).expect("no variable is not an error"),
            ),
        ] {
            assert!(!it.is_on(), "{what} is on");
            assert_eq!(
                it.permits(&offering(&token)),
                Permitted::NotEnabled,
                "{what} admitted a credential"
            );
        }
    }

    /// Set to spaces is set to nothing, and is **off** rather than a
    /// credential of spaces.
    #[test]
    fn a_variable_set_to_nothing_usable_is_off() {
        let blank = Provisioning::from_env(Some("   ".into())).expect("blank is not an error");
        assert!(!blank.is_on());
    }

    #[test]
    fn a_credential_shorter_than_the_minimum_stops_start_up() {
        let short = "x".repeat(MINIMUM_TOKEN - 1);
        let refused = Provisioning::from_env(Some(short)).expect_err("too short to start with");
        assert!(
            format!("{refused:#}").contains(TOKEN_ENV),
            "the refusal has to name the variable, or an operator cannot act on it: {refused:#}"
        );

        // The control: one character more and it starts. Without this the
        // assertion above would hold for a `from_env` that refused every
        // value.
        let just_long_enough = "x".repeat(MINIMUM_TOKEN);
        assert!(Provisioning::from_env(Some(just_long_enough))
            .expect("the minimum is a minimum, not a floor to clear")
            .is_on());
    }

    /// The credential is trimmed on both sides, so a value that came out of a
    /// file with a newline on it is the same credential.
    #[test]
    fn surrounding_space_is_not_part_of_the_credential() {
        let token = "x".repeat(MINIMUM_TOKEN);
        let on = Provisioning::from_env(Some(format!("  {token}\n"))).expect("a credential");
        assert_eq!(on.permits(&offering(&token)), Permitted::Yes);
        assert_eq!(on.permits(&offering(&format!(" {token} "))), Permitted::Yes);
    }

    #[test]
    fn the_wrong_credential_and_no_credential_are_both_refused() {
        let on = Provisioning::with_token("the-credential");
        assert_eq!(on.permits(&HeaderMap::new()), Permitted::WrongCredential);
        assert_eq!(on.permits(&offering("")), Permitted::WrongCredential);
        assert_eq!(
            on.permits(&offering("the-credentialx")),
            Permitted::WrongCredential
        );
        // A prefix of the credential, which is the one a comparison that
        // stopped at the first difference would be most likely to leak.
        assert_eq!(
            on.permits(&offering("the-credentia")),
            Permitted::WrongCredential
        );
    }

    /// Two credentials is no credential, whichever one is right.
    ///
    /// Both orders, because the point is that neither position wins:
    /// `HeaderMap::get` answers the first value, so a test that only sent
    /// the correct one second would pass against a `permits` with this check
    /// deleted.
    #[test]
    fn the_header_arriving_twice_admits_nobody() {
        let on = Provisioning::with_token("the-credential");
        for pair in [
            ["the-credential", "something-else"],
            ["something-else", "the-credential"],
        ] {
            let mut headers = HeaderMap::new();
            for value in pair {
                headers.append(HEADER, value.parse().expect("a header value"));
            }
            assert_eq!(
                on.permits(&headers),
                Permitted::Repeated,
                "{pair:?} is two credentials and neither of them wins"
            );
        }
    }

    /// Nothing that prints this prints the credential or its digest.
    ///
    /// Compared whole rather than searched, because the two shapes that could
    /// go wrong print the digest differently: a `#[derive(Debug)]` on an
    /// `Option<[u8; 32]>` writes it in **decimal**, so a test looking for hex
    /// would pass against the one change that would actually leak it.
    #[test]
    fn it_does_not_print_what_it_holds() {
        let token = "x".repeat(MINIMUM_TOKEN);
        let printed = format!("{:?}", Provisioning::with_token(&token));
        assert!(!printed.contains(&token), "the credential: {printed}");
        assert_eq!(printed, "Provisioning { on: true }");
        assert_eq!(
            format!("{:?}", Provisioning::default()),
            "Provisioning { on: false }"
        );
    }
}
