//! The second step of `password+code`: eight digits, emailed, and what
//! stops somebody guessing them.
//!
//! A correct password opens a **challenge** rather than a session. The code
//! goes to the address on the account, and returning it does two things at
//! once: it opens the session, and it proves the person holds that mailbox.
//! The second is the whole reason this way exists —
//! [`crate::auth::policy::Way::proves_email`] is where that is argued.
//!
//! ## In memory, like the authorizations beside it
//!
//! `AppState::pending` keeps half-finished OAuth authorizations in memory on
//! the grounds that *"an authorization nobody finished should not survive a
//! restart, and there is nothing here worth persisting"*, and the password
//! lockout in `api::auth` keeps its counters there for a sharper reason —
//! *"losing it on restart costs an attacker one restart's worth of
//! patience"*. This is both of those.
//!
//! **What it costs is stated rather than discovered, because it happens on
//! every upgrade.** A control plane that restarts while somebody is holding a
//! code in their mailbox loses their challenge: the code they type is refused
//! as unknown and they start again from the password. That is a few seconds
//! for the person and it is bounded by how long an upgrade takes. The
//! alternative is a table, a sweep, an entry in the isolation inventory and a
//! row-level-security decision, for a value whose whole life is ten minutes —
//! and a code that outlives a restart is also a code that outlives a restart
//! for whoever is guessing at it.
//!
//! The one thing that must *not* be in memory is the proof. That is
//! `users.email_proven_at`, a column, written in the same request that
//! consumes the challenge.
//!
//! ## What stops it being guessed
//!
//! The password lockout in `api::auth` counts wrong *passwords* per username
//! and cannot see any of this. Without its own limit a short numeric code is
//! brute-forceable by whoever already has the password — which is precisely
//! the person this step exists to stop — so there are four, and they are four
//! rather than one because each closes a different way round:
//!
//! | | |
//! |---|---|
//! | [`WRONG`] guesses, then the challenge is dead | the direct attack |
//! | [`GOOD_FOR`], then the code is | a code read off a screen later |
//! | a correct code **consumes** the challenge | the same code used twice |
//! | the counter is the **person's**, not the challenge's | asking for a new code to get fresh guesses |
//!
//! The fourth is the one that is easy to leave out. A fresh challenge with a
//! fresh allowance turns five guesses into five per request, so wrong guesses
//! and codes issued are both counted against the account for a whole
//! [`WINDOW`], and a new code replaces the old one without touching either.
//!
//! **The limit is on the challenge, not on the account.** Running out means
//! *this attempt* is over and the next one starts with a new code; it never
//! means the account is shut, because that would turn somebody guessing at
//! you into somebody able to keep you out. The window costs an attacker who
//! already holds the password 285 years at eight digits, and costs a person
//! who mistyped their code a second email.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How many wrong codes before this attempt is over.
const WRONG: usize = 5;

/// How many codes one account may be sent inside a [`WINDOW`].
///
/// Higher than [`WRONG`] because asking again is the legitimate remedy for
/// almost everything — a message that went to spam, a code that expired while
/// somebody was looking for their phone — and because every one of them costs
/// an email that somebody has to receive.
const ISSUED: usize = 5;

/// How long a code is good for.
///
/// Long enough to switch to a mail client, find the message and come back;
/// short enough that a code left on a screen is not a credential.
const GOOD_FOR: Duration = Duration::from_secs(10 * 60);

/// How long the counters above are remembered.
///
/// The same fifteen minutes the password lockout uses, so the two speed bumps
/// on one door do not have two different ideas of how long "a while" is.
const WINDOW: Duration = Duration::from_secs(15 * 60);

/// Eight digits, which is what [`crate::auth::policy::Step::Code`] promises.
const DIGITS: u32 = 8;

/// One code, waiting to be returned.
struct Live {
    /// The id the client holds. Unguessable, so the endpoint that answers a
    /// challenge cannot be reached at all by somebody who did not complete
    /// the password step.
    id: String,
    code: String,
    /// **The address this code was sent to**, carried rather than read off
    /// the row again when it comes back.
    ///
    /// The ten minutes in between are long enough for the address to change —
    /// through `PUT /auth/email` on a session this person already has, or an
    /// administrator's `PATCH /users/{id}`. Proving whatever the column holds
    /// at the moment the code returns would file a proof of the old address
    /// against the new one. `accounts::prove_email` takes this and proves
    /// nothing if it no longer matches.
    address: String,
    expires: Instant,
}

/// What one account has been doing at this door inside a [`WINDOW`].
///
/// Kept per person rather than per challenge, which is the whole of the
/// fourth limit above.
struct Guessing {
    wrong: usize,
    issued: usize,
    since: Instant,
    live: Option<Live>,
}

impl Guessing {
    fn fresh() -> Self {
        Self {
            wrong: 0,
            issued: 0,
            since: Instant::now(),
            live: None,
        }
    }

    /// A window that has passed starts again, so a mistyped code this morning
    /// is not half of this afternoon's allowance.
    fn renewed(self) -> Self {
        if self.since.elapsed() >= WINDOW {
            Self::fresh()
        } else {
            self
        }
    }
}

/// Why a code was not accepted.
///
/// Four cases rather than one because the person reading them can do
/// something different about each — see `auth::copy`, which is where they are
/// turned into sentences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// No challenge with that id: never existed, already used, replaced by a
    /// newer code, or lost to a restart.
    Unknown,
    /// The code was right once and is not any more.
    Expired,
    /// Wrong, and there are guesses left.
    Wrong,
    /// Wrong, and that was the last one. This attempt is over.
    OutOfGuesses,
}

/// Why a code could not be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSent {
    /// Too many codes for this account inside the window.
    TooMany,
}

/// A challenge answered correctly.
pub struct Answered {
    /// Whose account it was.
    pub user_id: String,
    /// The address the code went to, for the proof.
    pub address: String,
}

/// A challenge that has just been opened.
pub struct Opened {
    /// What the client sends back beside the code.
    pub id: String,
    /// The eight digits, for the message. **Said once** — it is not kept
    /// anywhere this can be read from again.
    pub code: String,
    /// How long they have, for the message and for the interface.
    pub good_for: Duration,
}

/// Every live challenge, by the account it belongs to.
///
/// One lock rather than a map per index: there are at most a handful of these
/// at a time on any deployment, every operation touches both halves, and a
/// second lock would be a second thing to take in the right order.
fn held() -> &'static Mutex<HashMap<String, Guessing>> {
    static HELD: OnceLock<Mutex<HashMap<String, Guessing>>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(HashMap::new()))
}

/// How long a code is good for.
///
/// Published so that an endpoint which answers **before** deciding whether
/// to send one can still say it. `POST /auth/first-signin` returns the same
/// body for an address it found and one it did not, so the figure cannot
/// come off an [`Opened`] — there may not be one.
pub const fn good_for() -> Duration {
    GOOD_FOR
}

/// How many codes one account may be sent inside a window.
///
/// Published for [`good_for`]'s reason, one door along. The multiplier in
/// the amplification `auth::signups` bounds is **this number** — every
/// account a signup manufactures is a fresh entitlement to this many emails
/// — so the test that holds the bound states it as this rather than as a
/// `5` written out, which would be a figure in a test that nothing keeps
/// true.
pub const fn issued() -> usize {
    ISSUED
}

/// Open a challenge for this account, replacing any it already had.
///
/// **Replacing rather than returning the old one**, so that a second request
/// is a second code and the first stops working — somebody who asked twice
/// because the first message was slow must not have two live codes, and the
/// person who reads the older message over their shoulder has nothing.
pub fn open(user_id: &str, address: &str) -> Result<Opened, NotSent> {
    open_for(user_id, address, GOOD_FOR)
}

/// [`open`], with the life of the code as a parameter.
///
/// Split out so that the expiry can be asserted on the path production
/// takes rather than on a second one: `open` is this function with
/// [`GOOD_FOR`] bound, so a test that passes zero is exercising the same
/// comparison the real code does, not a branch written for it.
fn open_for(user_id: &str, address: &str, good_for: Duration) -> Result<Opened, NotSent> {
    let mut held = held().lock().unwrap();
    let entry = held
        .remove(user_id)
        .map(Guessing::renewed)
        .unwrap_or_else(Guessing::fresh);

    if entry.issued >= ISSUED {
        // Put it back: the window is what the refusal is about, and dropping
        // the entry here would reset it.
        held.insert(user_id.to_string(), entry);
        return Err(NotSent::TooMany);
    }

    let id = mint_id();
    let code = mint_code();
    held.insert(
        user_id.to_string(),
        Guessing {
            issued: entry.issued + 1,
            live: Some(Live {
                id: id.clone(),
                code: code.clone(),
                address: address.to_string(),
                expires: Instant::now() + good_for,
            }),
            // Wrong guesses are deliberately carried over. See the module
            // documentation: without this, asking for another code is a way
            // to buy another five.
            ..entry
        },
    );

    Ok(Opened { id, code, good_for })
}

/// Answer a challenge. `Ok` is the account id, and the challenge is gone.
///
/// **Consumed on success**, which is the single-use half: the entry is
/// removed entirely, so the same code cannot open a second session and the
/// counters start clean for whatever this person does next.
pub fn answer(id: &str, code: &str) -> Result<Answered, Refused> {
    let mut held = held().lock().unwrap();

    // The id is 32 characters of randomness, so this finds at most one and
    // finds it only for somebody who completed the password step.
    let Some(user_id) = held
        .iter()
        .find(|(_, g)| g.live.as_ref().is_some_and(|l| l.id == id))
        .map(|(k, _)| k.clone())
    else {
        return Err(Refused::Unknown);
    };

    answer_held(&mut held, user_id, code)
}

/// Answer the live challenge of **this account**, with no handle.
///
/// **For [`crate::auth::policy::Way::CodeThenPassword`], which has no
/// earlier step for a handle to come out of.** `password+code` hands back an
/// unguessable id because the password step has already happened and the id
/// is what proves it did; the first sign-in of an account with no password
/// has nothing before the code, so an id minted at the first step would be
/// handed to whoever typed the address — which is whoever is guessing — and
/// would protect nothing.
///
/// What is left is the code, which is what the limits in this module are
/// sized for: five guesses at eight digits inside a [`WINDOW`], counted
/// against the account rather than against the attempt. Those are the same
/// numbers `password+code` relies on and they are not weakened here.
///
/// **It also removes an oracle rather than adding one.** With no handle,
/// `POST /auth/first-signin` has nothing account-shaped to return, so it can
/// answer an address that has an account waiting and one that has never
/// existed with the same body — and an address with no entry here refuses
/// exactly as a wrong code does.
///
/// Every other property is this module's, unchanged: the counters are the
/// account's, a correct code consumes the challenge, and an expired one is
/// refused without costing a guess.
pub fn answer_as(user_id: &str, code: &str) -> Result<Answered, Refused> {
    let mut held = held().lock().unwrap();
    if held.get(user_id).is_none_or(|g| g.live.is_none()) {
        return Err(Refused::Unknown);
    }
    answer_held(&mut held, user_id.to_string(), code)
}

/// The half both of the above share, with the account already found.
///
/// One copy, because the four limits in this module's table are four
/// statements about *this* function, and a second copy would be four
/// statements that have to stay true twice.
fn answer_held(
    held: &mut HashMap<String, Guessing>,
    user_id: String,
    code: &str,
) -> Result<Answered, Refused> {
    let entry = held.get_mut(&user_id).expect("just found it");
    let live = entry.live.as_ref().expect("just matched on it");

    if Instant::now() >= live.expires {
        entry.live = None;
        return Err(Refused::Expired);
    }

    // Constant time, so the wrong answer takes as long as the nearly-right
    // one. Eight digits is a small enough space that a character-by-character
    // oracle would be worth having.
    if same(&live.code, &as_typed(code)) {
        let address = live.address.clone();
        held.remove(&user_id);
        return Ok(Answered { user_id, address });
    }

    entry.wrong += 1;
    if entry.wrong >= WRONG {
        // The code goes; the counters stay for the rest of the window, so
        // asking for another one does not hand back a fresh allowance.
        entry.live = None;
        return Err(Refused::OutOfGuesses);
    }
    Err(Refused::Wrong)
}

/// A mailbox proved, waiting for the password that finishes the way.
///
/// **The second half of [`crate::auth::policy::Way::CodeThenPassword`],
/// and why there is a handle here and not at the first step.** The code step
/// has nothing before it, so a handle minted there would be handed to
/// whoever typed an address — see [`answer_as`]. By the time one of these
/// exists a correct code has come back out of a mailbox, so the handle
/// stands for something that was actually demonstrated, which is exactly
/// what `password+code`'s challenge id stands for one step earlier.
///
/// It is what stops `POST /auth/first-signin/password` being reachable by
/// anybody who did not read the code: 24 bytes of randomness, from
/// [`mint_id`], the same place a session token comes from.
///
/// In memory and lost on a restart, for this module's reason. What that
/// costs is one more code for somebody who was choosing a password at the
/// moment of an upgrade.
struct Proved {
    user_id: String,
    /// The address the code went to. Carried, rather than read off the row
    /// when the password arrives, for [`Live::address`]'s reason — and
    /// `accounts::set_first_password` writes nothing if the row no longer
    /// holds it.
    address: String,
    expires: Instant,
}

/// What the client holds between the code and the password.
pub struct Claim {
    pub handle: String,
    pub good_for: Duration,
}

/// Every proved mailbox waiting for a password, by handle.
///
/// A second map rather than a field on [`Guessing`], because a correct code
/// **consumes** the challenge — that is the third of this module's four
/// limits — so there is no entry left to hang it on. Keyed by the handle
/// rather than by the account, so claiming one is a lookup rather than a
/// scan and so an account cannot be named by anybody who has not got one.
fn proved() -> &'static Mutex<HashMap<String, Proved>> {
    static PROVED: OnceLock<Mutex<HashMap<String, Proved>>> = OnceLock::new();
    PROVED.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Record that this mailbox has been proved, and hand back the handle.
///
/// **Any earlier one for the same account goes.** Two live handles for one
/// account would mean a code answered twice leaves a spare, and the person
/// who read the older message over somebody's shoulder should have nothing.
/// It is `open`'s rule, one step along.
///
/// The same [`GOOD_FOR`] the code gets: long enough to choose a password,
/// short enough that a tab left open overnight is not a credential.
pub fn prove(user_id: &str, address: &str) -> Claim {
    let mut proved = proved().lock().unwrap();
    proved.retain(|_, p| p.user_id != user_id && Instant::now() < p.expires);

    let handle = mint_id();
    proved.insert(
        handle.clone(),
        Proved {
            user_id: user_id.to_string(),
            address: address.to_string(),
            expires: Instant::now() + GOOD_FOR,
        },
    );
    Claim {
        handle,
        good_for: GOOD_FOR,
    }
}

/// Spend a handle. `Ok` is whose mailbox it was, and the handle is gone.
///
/// **Consumed whether or not what follows succeeds**, which is the opposite
/// of a retry loop and is deliberate: the handle stands for one proof of one
/// mailbox, and the act it authorises — choosing the first password this
/// account has ever had — happens once. Somebody whose password was refused
/// for being too short asks for another code, which costs them an email and
/// nobody anything else.
///
/// [`Refused::Unknown`] for a handle that never existed, has been spent, or
/// was replaced; [`Refused::Expired`] for one past its ten minutes. The
/// caller collapses both into one sentence — see `auth::copy`.
pub fn claim(handle: &str) -> Result<Answered, Refused> {
    let mut proved = proved().lock().unwrap();
    let Some(entry) = proved.remove(handle) else {
        return Err(Refused::Unknown);
    };
    if Instant::now() >= entry.expires {
        return Err(Refused::Expired);
    }
    Ok(Answered {
        user_id: entry.user_id,
        address: entry.address,
    })
}

/// Forget everything about this account's attempts, challenge and counters
/// alike.
///
/// **One caller: a send that failed.** Nothing reached a mailbox, so nothing
/// was spent — somebody retrying against a relay that has just been fixed
/// should not find they have used up their allowance on sends that never
/// happened.
///
/// It resets the wrong-guess counter too, which is only safe because the
/// trigger is not something a caller can arrange: reaching it takes a
/// correct password *and* a relay that refuses, and a relay that refuses is
/// sending nobody a code to guess at.
///
/// Tests also use it to put the process-wide store back between cases.
pub fn forget(user_id: &str) {
    held().lock().unwrap().remove(user_id);
    // And any mailbox this account had proved but not yet turned into a
    // password. Nothing is spent by a send that failed, and a proof left
    // behind would outlive the attempt it belonged to.
    proved().lock().unwrap().retain(|_, p| p.user_id != user_id);
}

/// A code with every space taken out of it.
///
/// **`trim` was not enough, and the difference is the whole of a bug.** The
/// message used to put the code on the page as `1234 5678`, so the most
/// ordinary thing anybody could do — select it, copy it, paste it — produced
/// a string with a space in the middle, which `trim` leaves exactly where it
/// is. The code was refused and the screen said it was not the code that was
/// sent. `mail::copy::sign_in_code` no longer writes that space; this is why
/// a message already sitting in somebody's inbox still works, and why typing
/// a code the way it was shown to you last week is not an error.
///
/// Every whitespace character rather than the space alone: a copy out of a
/// terminal or a mail client brings a newline or a non-breaking space with
/// it, and none of those are a digit anybody typed.
fn as_typed(code: &str) -> String {
    code.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Whether two strings of equal length are the same, in constant time.
///
/// Length is compared first and leaks: both sides are eight digits by
/// construction, so the only thing a length tells an attacker is that they
/// typed the wrong number of characters, which they can already see.
fn same(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// The handle the client sends back. The same shape as a session token, and
/// from the same place.
fn mint_id() -> String {
    use password_hash::rand_core::{OsRng, RngCore};

    let mut bytes = [0u8; 24];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Eight digits, uniformly.
///
/// **Rejection sampling rather than `% 100_000_000`.** `u32::MAX` is not a
/// multiple of a hundred million, so the remainder would make the first
/// ninety-five million codes about 2% likelier than the rest. That is not
/// enough to matter against five guesses, and it is the kind of thing that
/// gets copied into somewhere it does matter.
fn mint_code() -> String {
    use password_hash::rand_core::{OsRng, RngCore};

    let span = 10u32.pow(DIGITS);
    let ceiling = (u32::MAX / span) * span;
    loop {
        let drawn = OsRng.next_u32();
        if drawn < ceiling {
            return format!("{:0width$}", drawn % span, width = DIGITS as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A different account per test, because the store is process-wide and
    /// the suite runs in parallel.
    fn somebody() -> String {
        ulid::Ulid::new().to_string()
    }

    const AT: &str = "kevin@example.test";

    /// What `answer` is expected to give back for this account.
    fn opens(who: &str) -> Result<Answered, Refused> {
        Ok(Answered {
            user_id: who.to_string(),
            address: AT.to_string(),
        })
    }

    #[test]
    fn a_code_is_eight_digits_and_not_the_same_one_twice() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let code = mint_code();
            assert_eq!(code.len(), 8, "{code} is not eight digits");
            assert!(code.chars().all(|c| c.is_ascii_digit()), "{code}");
            seen.insert(code);
        }
        // Two hundred draws from a hundred million should collide with
        // probability about 1 in 5000. A generator that is stuck returns one.
        assert!(seen.len() > 190, "only {} distinct codes", seen.len());
    }

    #[test]
    fn the_right_code_opens_it_once_and_then_it_is_gone() {
        let who = somebody();
        let opened = open(&who, AT).expect("a first code");
        assert_eq!(answer(&opened.id, &opened.code), opens(&who));
        assert_eq!(
            answer(&opened.id, &opened.code),
            Err(Refused::Unknown),
            "a code that has been used is worth nothing"
        );
    }

    #[test]
    fn five_wrong_guesses_end_the_attempt() {
        let who = somebody();
        let opened = open(&who, AT).expect("a code");
        let wrong = wrong_code(&opened.code);

        for n in 1..WRONG {
            assert_eq!(answer(&opened.id, &wrong), Err(Refused::Wrong), "guess {n}");
        }
        assert_eq!(answer(&opened.id, &wrong), Err(Refused::OutOfGuesses));
        assert_eq!(
            answer(&opened.id, &opened.code),
            Err(Refused::Unknown),
            "the real code stops working too — the attempt is over, not the guess"
        );
        forget(&who);
    }

    /// **The limit that is easy to leave out.** A fresh challenge with a
    /// fresh allowance makes the one above worth nothing: five guesses, ask
    /// again, five more, for ever.
    #[test]
    fn asking_for_another_code_does_not_buy_more_guesses() {
        let who = somebody();
        let first = open(&who, AT).expect("a code");
        let wrong = wrong_code(&first.code);

        for _ in 1..WRONG {
            assert_eq!(answer(&first.id, &wrong), Err(Refused::Wrong));
        }

        let second = open(&who, AT).expect("another code");
        assert_eq!(
            answer(&second.id, &wrong_code(&second.code)),
            Err(Refused::OutOfGuesses),
            "the counter is the account's, so a new code inherits what is left of it"
        );
        forget(&who);
    }

    #[test]
    fn a_new_code_replaces_the_one_before_it() {
        let who = somebody();
        let first = open(&who, AT).expect("a code");
        let second = open(&who, AT).expect("another");
        assert_ne!(first.id, second.id);

        assert_eq!(
            answer(&first.id, &first.code),
            Err(Refused::Unknown),
            "the older message is worth nothing once a newer one has been sent"
        );
        assert_eq!(answer(&second.id, &second.code), opens(&who));
    }

    #[test]
    fn only_so_many_codes_go_out_in_one_window() {
        let who = somebody();
        for n in 1..=ISSUED {
            open(&who, AT).unwrap_or_else(|_| panic!("code {n} of {ISSUED}"));
        }
        assert_eq!(open(&who, AT), Err(NotSent::TooMany));
        forget(&who);
    }

    /// A handle nobody was given reaches nothing, even while a challenge for
    /// that very account is live.
    #[test]
    fn a_challenge_cannot_be_answered_without_its_handle() {
        let who = somebody();
        let opened = open(&who, AT).expect("a code");
        assert_eq!(
            answer(&mint_id(), &opened.code),
            Err(Refused::Unknown),
            "the right code under the wrong handle is not an answer"
        );
        forget(&who);
    }

    /// A code that has run out is refused as *expired* rather than as
    /// wrong, and it does not cost a guess — somebody who waited too long has
    /// not failed a check, they have missed a deadline.
    #[test]
    fn a_code_that_has_run_out_is_no_longer_an_answer() {
        let who = somebody();
        let opened = open_for(&who, AT, Duration::ZERO).expect("a code");
        assert_eq!(answer(&opened.id, &opened.code), Err(Refused::Expired));

        // And the attempt is not spent: the next code still has its full
        // allowance.
        let again = open(&who, AT).expect("another code");
        assert_eq!(answer(&again.id, &again.code), opens(&who));
    }

    /// **The bug this was reported as, end to end.**
    ///
    /// Not *does `answer` accept a string with a space in it* — that is the
    /// mechanism, and a test of the mechanism alone would stay green while
    /// the message went on writing something the field refused. This takes
    /// the code out of the message `api::auth` actually sends, the way a
    /// pointer takes it, and answers the challenge with it.
    ///
    /// The two candidates disagree here, which is the point of the fixture:
    /// with the message grouping the digits, the line this copies is
    /// `1234 5678` and `trim` leaves the space in the middle, so this fails.
    #[test]
    fn the_code_out_of_the_email_is_the_code_that_works() {
        let who = somebody();
        let opened = open(&who, AT).expect("a code");
        let written = crate::mail::copy::sign_in_code(Some("West Labs"), &opened.code, 10);

        // The two places the message puts it: its own line in the body, and
        // the end of the subject, which is what a notification preview shows.
        let from_the_body = written.body.lines().nth(2).expect("the code's own line");
        let from_the_subject = written.subject.rsplit_once(": ").expect("a subject").1;
        assert_eq!(
            from_the_body, from_the_subject,
            "the body and the subject disagree about what the code is"
        );
        assert_eq!(
            from_the_body, opened.code,
            "the message writes something other than the code it was given"
        );

        assert_eq!(answer(&opened.id, from_the_body), opens(&who));
    }

    /// A code from a message sent before that fix, or retyped the way one of
    /// those taught somebody to type it.
    ///
    /// The client sends eight digits and no spaces, so this is the server
    /// standing on its own: a code that reaches it with a space in the middle
    /// is the code, and the person holding it should not be the one who finds
    /// out which build sent their email.
    #[test]
    fn a_code_with_a_space_in_the_middle_is_still_the_code() {
        let who = somebody();
        let opened = open(&who, AT).expect("a code");
        let grouped = format!("{} {}", &opened.code[..4], &opened.code[4..]);
        assert_eq!(answer(&opened.id, &grouped), opens(&who));
    }

    /// Whitespace at either end as well as in the middle: a selection that
    /// took the indent and the line ending with it, which is what dragging
    /// across a line in a mail client gives you.
    ///
    /// **Not a separate case for the ends alone.** `trim` already handled
    /// those, so a fixture that only had whitespace at the ends would pass
    /// against the build this ticket is fixing and prove nothing.
    #[test]
    fn whitespace_anywhere_in_a_pasted_code_is_not_part_of_it() {
        let who = somebody();
        let opened = open(&who, AT).expect("a code");
        let dragged = format!("\t{} {}\r\n", &opened.code[..4], &opened.code[4..]);
        assert_eq!(answer(&opened.id, &dragged), opens(&who));
    }

    /// **The control on the three above.** Taking whitespace out must not
    /// turn a wrong code into a right one, and it must not let a short code
    /// in by padding itself to the right length.
    #[test]
    fn taking_the_spaces_out_does_not_make_a_wrong_code_right() {
        let who = somebody();
        let opened = open(&who, AT).expect("a code");

        // The right digits with one of them missing, spaced out to eight
        // characters. A comparison that ignored length, or that compared
        // before stripping, would let this through.
        let short = format!("{} {}", &opened.code[..4], &opened.code[4..7]);
        assert_eq!(short.len(), 8);
        assert_eq!(answer(&opened.id, &short), Err(Refused::Wrong));

        let wrong = wrong_code(&opened.code);
        let spaced = format!("{} {}", &wrong[..4], &wrong[4..]);
        assert_eq!(answer(&opened.id, &spaced), Err(Refused::Wrong));

        // And the real one still opens it, so the two refusals above were
        // about the codes and not about the challenge having gone.
        assert_eq!(answer(&opened.id, &opened.code), opens(&who));
    }

    /* ── Answering without a handle, for the first sign-in ─────────── */

    /// **The same code, the same limits, reached by the account instead of
    /// by a handle.**
    ///
    /// `answer_as` exists so that `POST /auth/first-signin` can answer an
    /// address it knows and one it does not with the same body. What it must
    /// not do is be a second, weaker door: every property the table at the
    /// top of this module claims is a property of `answer_held`, which both
    /// paths go through, and this is that driven rather than asserted.
    #[test]
    fn a_code_answered_by_account_is_the_same_code_with_the_same_limits() {
        let who = somebody();
        let opened = open(&who, AT).expect("a code");

        // The right code opens it once, and the challenge is consumed.
        assert_eq!(answer_as(&who, &opened.code), opens(&who));
        assert_eq!(
            answer_as(&who, &opened.code),
            Err(Refused::Unknown),
            "a code that has been used is worth nothing, by either route"
        );

        // Five wrong guesses end the attempt, counted against the account.
        let opened = open(&who, AT).expect("another code");
        let wrong = wrong_code(&opened.code);
        for n in 1..WRONG {
            assert_eq!(answer_as(&who, &wrong), Err(Refused::Wrong), "guess {n}");
        }
        assert_eq!(answer_as(&who, &wrong), Err(Refused::OutOfGuesses));
        assert_eq!(
            answer_as(&who, &opened.code),
            Err(Refused::Unknown),
            "the real code stops working too — the attempt is over"
        );
        forget(&who);
    }

    /// **An account with no live code is refused as `Unknown`**, which is
    /// what lets the first-sign-in endpoint answer an address it has never
    /// heard of identically to one it has.
    ///
    /// The whole point is that nothing here distinguishes *there is no
    /// account* from *there is no code for that account*: the caller has no
    /// account at all in the first case, so the lookup upstream hands this
    /// nothing, and this answers the same thing it would for a stranger.
    #[test]
    fn an_account_with_no_live_code_is_refused_like_any_other() {
        let who = somebody();
        assert_eq!(answer_as(&who, "12345678"), Err(Refused::Unknown));

        // And a wrong guess against a stranger costs nothing, so there is no
        // counter to read a difference out of either.
        assert_eq!(answer_as(&who, "87654321"), Err(Refused::Unknown));
        let opened = open(&who, AT).expect("a code");
        assert_eq!(
            answer_as(&who, &opened.code),
            opens(&who),
            "the guesses that reached nothing were not spent against them"
        );
    }

    /// The two routes reach one store, so a code opened for a handle can be
    /// answered without one and the other way round.
    ///
    /// **A control on the split**, rather than a behaviour anything relies
    /// on: if `answer_as` had been written against a second map, every
    /// assertion in the test above would still pass and the limits would be
    /// counted twice over.
    #[test]
    fn both_routes_reach_the_one_challenge() {
        let who = somebody();
        let opened = open(&who, AT).expect("a code");
        let wrong = wrong_code(&opened.code);

        assert_eq!(answer_as(&who, &wrong), Err(Refused::Wrong));
        assert_eq!(
            answer(&opened.id, &opened.code),
            opens(&who),
            "the handle still answers the challenge the account route guessed at"
        );
    }

    /* ── The handle between the code and the password ──────────────── */

    /// **A proof is spent once**, which is what stops one code becoming two
    /// first passwords.
    #[test]
    fn a_proved_mailbox_is_claimed_once() {
        let who = somebody();
        let claimed = prove(&who, AT);
        assert_eq!(
            claim(&claimed.handle).map(|a| (a.user_id, a.address)),
            Ok((who.clone(), AT.to_string()))
        );
        assert_eq!(
            claim(&claimed.handle).err(),
            Some(Refused::Unknown),
            "the handle is gone, so the second attempt reaches nothing"
        );
    }

    /// A handle nobody was given reaches nothing, even while a live one
    /// exists for that very account.
    #[test]
    fn a_proof_cannot_be_claimed_without_its_handle() {
        let who = somebody();
        let _live = prove(&who, AT);
        assert_eq!(claim(&mint_id()).err(), Some(Refused::Unknown));
    }

    /// **A second proof replaces the first**, so answering a code twice does
    /// not leave a spare handle behind.
    ///
    /// `open`'s rule, one step along, and for its reason: whoever read the
    /// older message over somebody's shoulder should have nothing.
    #[test]
    fn a_new_proof_replaces_the_one_before_it() {
        let who = somebody();
        let first = prove(&who, AT);
        let second = prove(&who, AT);
        assert_ne!(first.handle, second.handle);
        assert_eq!(claim(&first.handle).err(), Some(Refused::Unknown));
        assert!(claim(&second.handle).is_ok());
    }

    /// A send that failed takes the proof with it, along with the challenge.
    ///
    /// `forget`'s one caller is a send that never reached a mailbox, so
    /// nothing should be left standing from the attempt — including a proof
    /// from an earlier code in the same window.
    #[test]
    fn forgetting_an_account_takes_its_proof_too() {
        let who = somebody();
        let claimed = prove(&who, AT);
        forget(&who);
        assert_eq!(claim(&claimed.handle).err(), Some(Refused::Unknown));
    }

    /// The handle lives exactly as long as a code does.
    ///
    /// Read off [`GOOD_FOR`] rather than written down, so a change to how
    /// long a code is worth moves both and this keeps saying the same thing.
    #[test]
    fn a_proof_is_worth_what_a_code_is_worth() {
        let who = somebody();
        assert_eq!(prove(&who, AT).good_for, GOOD_FOR);
        assert_eq!(good_for(), GOOD_FOR);
        forget(&who);
    }

    #[test]
    fn comparing_codes_is_about_the_value_and_not_the_timing() {
        assert!(same("12345678", "12345678"));
        assert!(!same("12345678", "12345679"));
        assert!(!same("12345678", "1234567"));
        assert!(!same("", "0"));
        assert!(same("", ""));
    }

    impl PartialEq for Answered {
        fn eq(&self, other: &Self) -> bool {
            self.user_id == other.user_id && self.address == other.address
        }
    }
    impl std::fmt::Debug for Answered {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Answered")
                .field("user_id", &self.user_id)
                .field("address", &self.address)
                .finish()
        }
    }

    impl PartialEq for Opened {
        fn eq(&self, other: &Self) -> bool {
            self.id == other.id
        }
    }
    impl std::fmt::Debug for Opened {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Opened").field("id", &self.id).finish()
        }
    }

    fn wrong_code(right: &str) -> String {
        let mut wrong = mint_code();
        while wrong == right {
            wrong = mint_code();
        }
        wrong
    }
}
