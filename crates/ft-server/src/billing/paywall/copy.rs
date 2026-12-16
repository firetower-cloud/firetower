//! The one sentence this gate says.
//!
//! Here rather than inline for `api::selling::copy`'s reason: the set can be
//! read, reviewed and replaced without reading the gate.

/// Refused because the organisation has not been paid for.
///
/// **Nobody is accused of anything.** This is read by two kinds of person
/// and only one of them did anything: somebody who closed the tab halfway
/// through buying, and somebody who was invited into an organisation whose
/// administrator did. A sentence about not having paid would be wrong about
/// the second and unkind to the first, who is one screen away from finishing
/// and does not need to be told off on the way.
///
/// **And it is almost never read at all.** The client reads the *code*,
/// `SubscriptionRequired`, and draws the buy flow — which is a screen that
/// explains itself and needs no sentence over it. This is the answer for
/// everything else that reaches the gate: a script, a stale tab, a native
/// client that predates the code.
///
/// So it says what is true of the organisation and nothing about who is
/// reading, and it carries no remedy: the one remedy there is — finish
/// buying — is wrong for half the people who can read this, and a remedy
/// that is wrong for a reader is worse than none.
///
/// **No "yet".** It was there in the first draft and it is a claim rather
/// than a softener: it says the subscription has never started. That is true
/// of the organisation this gate was built for and false of one whose
/// subscription ended, which is the other way an organisation reaches this
/// refusal. One sentence that is true of both beats two that have to be kept
/// in step.
pub const NOT_SUBSCRIBED: &str = "This organisation does not have a subscription.";
