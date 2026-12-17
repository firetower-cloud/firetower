//! What the seat ceiling says when it refuses, in one place.
//!
//! Here rather than inline so the set can be read and reviewed without
//! reading the handlers — the arrangement `api::selling::copy` and
//! `invitations::copy` already have.
//!
//! **One sentence, and it is the only one.** The approved design draws the
//! cost of a seat *before* anybody types, so the ordinary way to meet a full
//! organisation is an offer rather than a refusal. This is what reaches
//! somebody who gets past that offer anyway: two administrators inviting into
//! the last seat at once, or a seat count that moved while a sheet was open.

/// Somebody tried to take on a holder with no seat free.
///
/// **Written for this change and through `human-ui-copy`.** Two sentences and
/// nine words: what is wrong, then what would be right.
///
/// *No seat is free* rather than *you have run out of seats* — the same
/// words the no-seat door uses, so an administrator and the person they
/// invited read the same fact. It states the position rather than blaming the
/// organisation for reaching it.
///
/// *Add one and try again* is the remedy, and it is the remedy **because it
/// costs money and says so**: adding a seat is a charge, and the sheet this
/// lands on prices it directly above this sentence. A refusal that said only
/// *no seat is free* would send somebody to a billing page to work out what
/// to do.
///
/// **It does not narrate the race.** *Somebody took the last seat* is both
/// machinery and frequently untrue — the seat count can also have been
/// reduced — and neither version changes what the administrator does next.
///
/// **One sentence for both doors.** Inviting and adding somebody directly are
/// the same act with the same cost, so *try again* rather than *invite
/// again*: the second would be wrong on the door that does not invite, and
/// two sentences for one refusal is two things to keep right.
pub const NO_SEAT_FREE: &str = "No seat is free. Add one and try again.";
