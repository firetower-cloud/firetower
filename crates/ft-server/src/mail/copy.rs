//! Every string a person reads out of the mail path, in one file.
//!
//! Here rather than beside the handler that returns it, for the reason the
//! engineering brief gives: copy is reviewed and replaced as a set, and copy
//! scattered through handlers is copy nobody can read as copy.
//!
//! **This is the server's half only.** A pane's labels, hints and empty state
//! are the client's and are drawn there; what is here is what the server
//! writes — the message a test send delivers, and the refusals that reach a
//! caller through `ApiError.message`. The interface for these settings is not
//! part of this slice, so every string below is reachable today through the
//! API and nothing else.
//!
//! The transport's own failure is deliberately absent. It is passed back
//! verbatim — see [`crate::mail::send`].

use super::Origin;

/// Asked to send with nothing configured.
///
/// Says what is missing rather than where to go. Whoever sees this asked to
/// send a test, so they are already looking at the settings; naming the two
/// fields that are empty is the only part they cannot work out.
pub const CANNOT_SEND_YET: &str =
    "This Firetower cannot send email yet. Set a server and a From address.";

/// A test send by somebody whose own account carries no address.
///
/// Reachable on a fresh self-hosted install, where the first administrator was
/// created from `ADMIN_USERNAME`/`ADMIN_INITIAL_PASSWORD` and was never asked
/// for an address. It names where to add one, because there is nothing else
/// the person can do about it from here.
pub const NO_ADDRESS_OF_YOUR_OWN: &str =
    "A test goes to your own address, and your account has none. Add one in Account.";

/// A host that is only whitespace.
pub const NEEDS_A_HOST: &str = "A mail server needs a host name.";

/// A port outside what a port can be.
pub const NEEDS_A_PORT: &str = "A port is between 1 and 65535.";

/// A From line that is not an address.
pub const NOT_A_FROM_ADDRESS: &str =
    "That is not a From address Firetower can read. Use name@example.com, or \
     Name <name@example.com>.";

/// A public address that is not a web address.
pub const NOT_A_PUBLIC_ADDRESS: &str =
    "The public address needs to start with https:// or http://.";

/// `FIRETOWER_SMTP_URL` that cannot be read.
///
/// **It never quotes the value.** The variable carries the password, and a
/// refusal that echoed it would put a credential in an error body and in
/// whatever reads error bodies.
pub const UNREADABLE_SMTP_URL: &str =
    "FIRETOWER_SMTP_URL could not be read as a mail server address. It wants \
     smtps://user:password@host:465, or smtp://user:password@host:587.";

/// A field this deployment sets in its environment.
///
/// Named rather than implied, which is the whole of acceptance criterion A5:
/// an operator who set a value somewhere else should be told where, not have
/// their edit quietly dropped.
///
/// **And what else is needed, which the first draft left out.** An
/// environment variable is read at boot, so somebody who edits `.env`,
/// reloads the pane and still sees the old value files a bug against the
/// pane. One more fact, the same length.
pub fn set_in_the_environment(what: &str, variable: &str) -> String {
    format!(
        "{what} is set in this deployment's environment, by {variable}. Change it there and restart."
    )
}

/// Somebody who is not an administrator, writing.
pub const ONLY_AN_ADMINISTRATOR_MAY_SET: &str =
    "only an administrator can change how this Firetower sends email";

/// Somebody who is not an administrator, testing.
pub const ONLY_AN_ADMINISTRATOR_MAY_TEST: &str = "only an administrator can send a test message";

/// What a test message says, as the person who pressed the button reads it.
///
/// **Written for the operator, because the operator is who receives it.** The
/// two facts they are testing for are that it arrived at all and that the
/// address every link is built from is the right one — the second is the one
/// nothing else in the product would ever show them, and a wrong public
/// address makes every sign-in code and every invitation land on somebody
/// else's server.
pub struct TestMessage {
    pub subject: String,
    pub body: String,
}

/// Whose Firetower a message came from, for the subject line and the sentence
/// under it.
///
/// **`{name} on Firetower` is two facts** — which organisation, and which
/// product — and somebody who belongs to several needs the first to tell this
/// message from the others in the list.
///
/// **They stop being two facts when the organisation is itself called
/// Firetower.** Firetower Cloud's is: `/bootstrap` on
/// `cloud.usefiretower.com` answers `"Firetower"`, so every first code it has
/// ever sent read *Set-up code for Firetower on Firetower* — the first
/// sentence a cloud customer reads from this product, and a redundancy that
/// reads like a bug because it is one.
///
/// **Collapsed where the two strings meet rather than by renaming the row.**
/// Any installation whose organisation shares the product's name has this,
/// so the copy layer is where it stays fixed; renaming one organisation fixes
/// one deployment. The collapsed form is the string the unnamed branch below
/// already sends, so nothing new is said here.
///
/// A self-hoster's *Acme on Firetower* is untouched, and is the common case.
fn whose(organization: Option<&str>) -> String {
    match organization {
        Some(name) if name.trim().eq_ignore_ascii_case("Firetower") => "Firetower".to_string(),
        Some(name) => format!("{name} on Firetower"),
        // Before the setup wizard has been finished there is no name to use,
        // and inventing one would put a word in the subject line that appears
        // nowhere else in the product.
        None => "Firetower".to_string(),
    }
}

pub fn test_message(organization: Option<&str>, origin: &Origin) -> TestMessage {
    let whose = whose(organization);
    TestMessage {
        subject: format!("Test message from {whose}"),
        body: format!(
            "Somebody pressed Send a test in {whose}.\n\n\
             Sign-in codes and invitations will reach this address.\n\n\
             Links in Firetower email are built from this address:\n\
             {origin}\n\n\
             Nothing was changed and nothing else was sent.\n",
            origin = origin.as_str(),
        ),
    }
}

/// What a sign-in code says.
///
/// **Written to be read in a notification preview**, which is where most of
/// these are read: the code is at the end of the subject line, so somebody can
/// often finish without opening the message.
///
/// **The code is written whole, and that is a fix rather than a default.**
/// It used to go out as `1234 5678`, on the argument that eight digits is
/// past what somebody holds in their head in one go and the gap is where they
/// look back. That is true of somebody retyping it and irrelevant to somebody
/// copying it, which is what most people do — and the space made the copy
/// fail, because the field it was pasted into compared it with the digits the
/// server was holding. The product handed over a string and then said it was
/// wrong. `challenge::answer` now takes the spaces out of whatever arrives,
/// so an older message still works; this is the other half, and it is the one
/// that stops the sharp edge being made in the first place.
///
/// Three facts and nothing else. It expires, it works once, and **receiving
/// it means somebody got the password right** — a code is only ever sent
/// after a password has matched, so this message arriving unasked is not a
/// nuisance, it is evidence. The last line says so and says what to do,
/// because nothing else in the product ever will.
pub struct SignInCode {
    pub subject: String,
    pub body: String,
}

/// What a **first-sign-in** code says.
///
/// Its own message rather than an argument to [`sign_in_code`], because two
/// of that one's three facts are false here. It is not a sign-in code: the
/// code confirms the address and then the person chooses a password, which
/// is a thing they have to be told is coming. And its last line —
/// *somebody else has your password* — names a password this account has
/// never had.
///
/// **The last line is the one that changed meaning.** An unexpected
/// `sign_in_code` is evidence: a code only ever goes out after a password
/// matched, so receiving one unasked means somebody has yours. An unexpected
/// one of *these* is not. Anybody who knows an address can ask for one, and
/// the honest thing to say is that it is worth nothing on its own.
///
/// ## The code is **not** in the subject, and [`sign_in_code`]'s is
///
/// That one puts the digits at the end of the subject on purpose, so a
/// notification preview is often enough to finish without opening the
/// message, and the argument for it is in that function. This one does the
/// opposite, and the asymmetry is the point rather than an inconsistency:
///
/// **a second-step code is half a credential, and this one is the whole
/// thing.** `sign_in_code` only ever goes out after a password has matched,
/// so somebody reading it off a lock screen still needs that password. This
/// code is the single thing standing between whoever can see the screen and
/// a password of their choosing on the account.
///
/// Subject lines also travel further than bodies — lock-screen previews,
/// watch notifications, and relay logs, which record a subject far more
/// readily than they record a body.
///
/// What it costs is the glance: somebody setting up has to open the message.
/// They are at a computer having just typed their address, which is the one
/// moment in this product where that is a reasonable thing to ask.
pub fn first_signin_code(organization: Option<&str>, code: &str, minutes: u64) -> SignInCode {
    let whose = whose(organization);
    SignInCode {
        subject: format!("Set-up code for {whose}"),
        body: format!(
            "Your code for {whose}:\n\n\
             {code}\n\n\
             It expires in {minutes} minutes and works once. Entering it confirms \
             this address and lets you choose your password.\n\n\
             If you did not ask for this, ignore it. Nothing happens without the code.\n",
        ),
    }
}

/// The code that **is** the sign-in, for [`crate::auth::policy::Way::Code`].
///
/// ## Why neither of the two beside it would do
///
/// This was nearly [`first_signin_code`] reused, and the message would have
/// been false in its most important sentence. That one ends *entering it
/// confirms this address and lets you choose your password*, and on this
/// way there is no password to choose — the code opens a session and the
/// walk is over. Its subject says *Set-up code*, which is wrong for
/// somebody who has had the account for a year.
///
/// [`sign_in_code`] is false in the other direction. Its last line —
/// *somebody else has your password* — is the right warning for a code
/// that only ever goes out **after** a password matched. Here anybody who
/// knows an address can cause one to be sent, so an unexpected message is
/// not evidence of anything and saying it is would send people to change a
/// password some of them do not have.
///
/// ## The code is not in the subject, for [`first_signin_code`]'s reason
///
/// That argument is about what the code is worth on its own, and it is
/// worth more here than anywhere else in the product: this one is the
/// whole credential, and what it opens is a session rather than a password
/// form. A subject travels further than a body — lock screens, watch
/// notifications, relay logs — so it carries the organisation and nothing
/// else.
///
/// ## One message for an account that exists and one made a moment ago
///
/// `api::auth::code_signin` creates an account where there is none, so
/// this message is read both by somebody signing in again and by somebody
/// who has just arrived. It says nothing that distinguishes them, which is
/// a property of the send path rather than a nicety: the message is built
/// after the answer has already gone, and a branch here would be a second
/// thing that varies with what was found.
///
/// It also means the sentence cannot welcome anybody or greet them back.
/// What it can do is the only thing either reader needs, which is give
/// them the digits and say what they are worth.
pub fn code_sign_in(organization: Option<&str>, code: &str, minutes: u64) -> SignInCode {
    let whose = whose(organization);
    SignInCode {
        subject: format!("Sign-in code for {whose}"),
        body: format!(
            "Your sign-in code for {whose}:\n\n\
             {code}\n\n\
             It expires in {minutes} minutes and works once.\n\n\
             If you did not ask to sign in, ignore this. Nothing happens \
             without the code.\n",
        ),
    }
}

pub fn sign_in_code(organization: Option<&str>, code: &str, minutes: u64) -> SignInCode {
    let whose = whose(organization);
    SignInCode {
        subject: format!("Sign-in code for {whose}: {code}"),
        body: format!(
            "Your sign-in code for {whose}:\n\n\
             {code}\n\n\
             It expires in {minutes} minutes and works once.\n\n\
             If you did not just sign in, somebody else has your password. \
             Change it.\n",
        ),
    }
}
