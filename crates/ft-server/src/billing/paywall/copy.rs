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

/// Refused for the same reason, said to an agent rather than to a browser.
///
/// **A different reader, which is the whole of why there are two.**
/// [`NOT_SUBSCRIBED`] is read by a client that already has the *code*,
/// `SubscriptionRequired`, and draws the buy flow over it — a screen that
/// explains itself and carries its own remedy. An agent's tool call has no
/// code, no screen and no next frame: this sentence is everything it gets,
/// and it reaches a person only if the agent repeats it.
///
/// So it carries the two things the browser's does not have to:
///
/// **The scope.** *No Firetower tool will run* rather than *this one did
/// not*. There are twenty-five of them behind one gate, and an agent told
/// only that `spawn` failed will try `children`, then `plan`, then the other
/// twenty-two. Saying it once is the difference between one refusal and a
/// loop.
///
/// **The remedy, which [`NOT_SUBSCRIBED`] deliberately omits.** That one is
/// read by somebody who may be one screen from finishing a purchase or may
/// have been invited into somebody else's organisation, and a remedy that is
/// wrong for half of them is worse than none. Here the reader is a machine
/// relaying to a person, and *an administrator subscribes* is the only thing
/// that ends this. `Me::must_subscribe` is routed to the buy flow for
/// `role == "admin"` and for nobody else, so the role named here is the role
/// that can act.
///
/// **No screen is named.** *Settings → Billing* was in the draft and came
/// out: it is a navigation path that an interface change can falsify
/// silently, and who-and-what is what ends the refusal. The administrator
/// who can act is already routed there.
///
/// **It opens with [`NOT_SUBSCRIBED`] verbatim**, which is a property rather
/// than a resemblance: `the_two_refusals_say_the_same_thing_about_the_same_state`
/// asserts `starts_with`, so the two cannot drift. One gate saying two
/// different things about one state is how the browser and the agent come to
/// disagree in front of the same customer, and a comment claiming they agree
/// is not the same as a test that fails when they stop.
///
/// That sentence is also the one phrasing true of both organisations that
/// reach here — one that never subscribed, one whose subscription ended —
/// where *has ended* and *has not started yet* are each false of one of
/// them. [`NOT_SUBSCRIBED`]'s own note on "yet" is the same argument.
///
/// **Two whole sentences, capitalised and stopped**, unlike the two refusals
/// beside it on this path — *the session that asked no longer exists* and
/// *the machine this session runs on is no longer in the fleet*. Those are
/// fragments completing `delegate::serve`'s *Firetower could not do that: …*
/// and take no terminal stop. This is not a fragment, and punctuating it as
/// one would leave its first sentence stopped and its second not.
pub const NO_TOOL_WHILE_UNPAID: &str = "This organisation does not have a subscription. \
     No Firetower tool will run until an administrator subscribes.";
