//! Every string a person reads out of the invitation path, in one file.
//!
//! Here rather than beside the handler that returns it, for the reason the
//! engineering brief gives: copy is reviewed and replaced as a set, and copy
//! scattered through handlers is copy nobody can read as copy.
//! `mail::copy` and `auth::copy` are the established shape.
//!
//! **This is the server's half only.** There is no invitation screen in
//! either client in this release, so every refusal below is reachable through
//! the API and nothing else, and the messages are written for whatever draws
//! them. The two messages that reach a *mailbox* are the exception: those are
//! read by somebody who has no interface at all.

use super::InvitationOutcome;

// ── refusals ──────────────────────────────────────────────────────────
//
// Lower case and no full stop, which is the house style for a refusal that
// reads as a clause: `api::users`'s "only an administrator can do that" and
// `mail::copy`'s two are the precedents. The ones that are whole sentences
// below are whole sentences because they say two things.

/// Somebody who is not an administrator of this organisation, inviting.
pub const ONLY_AN_ADMINISTRATOR_MAY_INVITE: &str = "only an administrator can invite somebody";

/// Somebody who is not an administrator, reading the list.
pub const ONLY_AN_ADMINISTRATOR_MAY_SEE: &str =
    "only an administrator can see who has been invited";

/// Somebody who is not an administrator, withdrawing one.
///
/// Its own sentence rather than the one above, because the person was not
/// trying to look at anything. The check is in front of the id lookup, so
/// saying which act was refused tells them nothing about what exists.
pub const ONLY_AN_ADMINISTRATOR_MAY_WITHDRAW: &str =
    "only an administrator can withdraw an invitation";

/// This deployment cannot prove an address, so no invitation could complete.
///
/// **The one refusal that is a product decision rather than a mistake.** An
/// invitation becomes a membership at the moment the address is proven, and
/// nothing proves an address on a deployment whose only way in is a password.
/// Offering invitations there would mean every one of them waiting for ever
/// with nothing to say so.
///
/// It names the thing the person can actually do. The deeper remedy — mail
/// configured, and sign-in codes permitted — is an operator's, has no screen
/// in this release, and naming it would point at nothing.
pub const NO_WAY_TO_PROVE_AN_ADDRESS: &str =
    "Invitations need a way of signing in that proves an email address, and this Firetower \
     has none. Add the account in People instead.";

/// An address with no account, on a deployment that cannot let a new one in.
///
/// **A different refusal from [`NO_WAY_TO_PROVE_AN_ADDRESS`], and which one
/// is given depends on who is at the address.** That one is for an address
/// that already has an account: the person has a password, and what is
/// missing is a way for them to prove their address. This one is for an
/// address with no account at all: the account this would make has no
/// password, so what is missing is the one way in that an account with no
/// password can walk.
///
/// A deployment can be in one state and not the other — an administrator who
/// forbids `code+password` keeps the first and loses this — so one sentence
/// for both would be wrong half the time.
///
/// It names the same remedy, because it is the same remedy: adding the
/// account directly works, and hands over a password.
pub const NO_WAY_IN_FOR_A_NEW_ACCOUNT: &str =
    "Inviting somebody who has no account needs a first sign-in by email code, and this \
     Firetower has none. Add the account in People instead.";

/// An address that is already in this organisation.
pub const ALREADY_HERE: &str = "That address is already in this organisation.";

/// A role that is neither of the two.
pub const NOT_A_ROLE: &str = "a role is admin or member";

/// Withdrawing an invitation that is not outstanding.
///
/// **One message for five states, and that is the point.** Never existed,
/// already accepted, already withdrawn, expired, and belonging to another
/// organisation all answer with this, with the same status and from the same
/// single statement — so an administrator of one organisation cannot learn
/// anything about another's by guessing ids. `api::auth::login` is the
/// established precedent for the principle: one answer for "no such user" and
/// for "wrong password".
///
/// It still says what to do, which a bare 404 would not: the three states
/// that are reachable from the list in front of them are named, without
/// saying which one this was.
pub const NOT_OUTSTANDING: &str =
    "That invitation is not outstanding. It was accepted, withdrawn, or has expired.";

// ── the message that reaches a mailbox ────────────────────────────────

/// What an invitation says.
///
/// **Best effort, and the invitation does not depend on it.** The row exists
/// and completes when the address is proven whether or not this was
/// delivered, so a deployment whose relay is broken has a feature that works
/// and a notification that did not arrive. `mail::available` is consulted
/// before an invitation is offered at all; this send is not gated on it.
pub struct Invited {
    pub subject: String,
    pub body: String,
}

/// Build it.
///
/// Three outcomes and three bodies, because each ends in a different
/// instruction: set up your account, sign in, or nothing. Folding them into
/// one would mean telling two thirds of the recipients to do something that
/// does not apply to them.
///
/// **The third no longer says to ask anybody for a password.** It said *an
/// account has been set up for you, ask {inviter} for its password*, which
/// was a credential travelling through a chat window and an administrator
/// who knew a password before its owner had changed it. An invited account
/// now has no password at all and chooses its own, so the message sends
/// them to the product rather than to a person.
///
/// **The third says what this deployment will actually ask them for, and
/// that is what `chooses_a_password` decides.** The sentence *You choose
/// your own password* was true of every deployment that could reach this
/// line while `code+password` was the only way in for an account with no
/// password. `code` and `google` are two more, and on a deployment standing
/// either the walk ends in a session and no password is ever asked for — so
/// the sentence was a false statement in the first message a new colleague
/// reads. `SignIn::a_first_signin_ends_in_a_password` is the question and
/// `api::invitations::invite` asks it.
///
/// **The paragraph that stands where it is false says less rather than
/// something else**, and names no mechanism at all: a deployment can offer
/// a code, or Google, or both, and the door handles whichever it is. What
/// the message owes a stranger is where to go, what joins them, and when the
/// offer runs out. *The day Google is wired, this is one of the places that
/// has to change* is what the note here used to say; this is that change.
pub fn invited(
    outcome: InvitationOutcome,
    organization: Option<&str>,
    inviter: &str,
    role: &str,
    origin: &str,
    expires_on: &str,
    chooses_a_password: bool,
) -> Invited {
    // Two names for one organisation, deliberately. `whose` says which
    // *product* as well as which company, which is what a subject line in a
    // stranger's inbox has to do; `here` is the company alone, for the
    // sentence inside the message, where "you join Acme on Firetower" reads
    // like a place nobody has heard of.
    //
    // Before the setup wizard has been finished there is no name to use and
    // both fall back to the product's, because inventing one would put a
    // word in a mailbox that appears nowhere else. `mail::copy` does the
    // same.
    let whose = match organization {
        None => "Firetower".to_string(),
        Some(name) => format!("{name} on Firetower"),
    };
    let here = organization.unwrap_or("Firetower");
    let what = match role {
        "admin" => "an administrator",
        _ => "a member",
    };

    match outcome {
        InvitationOutcome::Joined => Invited {
            subject: format!("{inviter} added you to {whose}"),
            body: format!(
                "{inviter} added you to {whose} as {what}.\n\n\
                 Sign in at {origin} to see it.\n"
            ),
        },
        InvitationOutcome::Waiting => Invited {
            subject: format!("{inviter} invited you to {whose}"),
            body: format!(
                "{inviter} invited you to {whose} as {what}.\n\n\
                 Sign in at {origin}\n\n\
                 You join {here} when you confirm this address with a sign-in code.\n\n\
                 The invitation expires on {expires_on}.\n"
            ),
        },
        InvitationOutcome::AccountCreated if chooses_a_password => Invited {
            subject: format!("{inviter} invited you to {whose}"),
            body: format!(
                "{inviter} invited you to {whose} as {what}.\n\n\
                 Set up your account at {origin}\n\n\
                 Firetower emails you a code to confirm this address. You choose your \
                 own password, and you join {here} when you do.\n\n\
                 The invitation expires on {expires_on}.\n"
            ),
        },
        InvitationOutcome::AccountCreated => Invited {
            subject: format!("{inviter} invited you to {whose}"),
            body: format!(
                "{inviter} invited you to {whose} as {what}.\n\n\
                 Sign in at {origin}\n\n\
                 You join {here} when you confirm this address.\n\n\
                 The invitation expires on {expires_on}.\n"
            ),
        },
    }
}
