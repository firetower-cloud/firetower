//! Which plan to move onto, given what the providers last said.
//!
//! Pure, and deliberately apart from the queries that answer it. Everything
//! here is a function of a set of readings and a clock, which is what lets the
//! whole ranking be tested exhaustively without a database — and the ranking is
//! the part of this feature that is easiest to get subtly wrong and hardest to
//! notice, because a wrong answer still switches onto *something*.
//!
//! ## The order, stated once
//!
//! Two plans are **excluded outright** rather than ranked low:
//!
//! 1. a plan whose provider is currently refusing, and
//! 2. a plan on an engine that cannot report a limit at all.
//!
//! Last in a ranked list still reads as a candidate. These are not candidates,
//! and `validate` ignoring the first is what let a switch land on an account
//! already known to be refusing.
//!
//! What is left is sorted by:
//!
//! 1. **the same provider as the plan being left**, first. A hand-off within
//!    one engine resumes the conversation; across engines it starts a new one
//!    beside it, which is a bigger thing to do to somebody mid-task.
//! 2. **most room left in the binding window** — the binding window being the
//!    *fullest* one, because the fullest is the one that runs out first and is
//!    therefore the one that decides when this plan stops.
//! 3. **the soonest reset**, on a tie. Two plans with identical headroom are
//!    separated by which one gets more back sooner.
//! 4. **a fresh reading above a stale one.** Staleness is relative to the
//!    window it describes — five hours for a 5-hour window, seven days for a
//!    7-day one — never a fixed number of minutes, because a seven-day reading
//!    an hour old is current and a five-hour reading an hour old is not.
//!
//! A plan with no reading at all is not excluded. It is unknown, not refused,
//! and a plan nothing has run on for a week is exactly the case this feature
//! exists to reach for.

use crate::Agent;

/// Whether this engine can ever raise a limit signal.
///
/// **Permanent, and not "no reading yet".** Kimi Code and Cursor Agent both go
/// through the ACP reader, which emits no limit event, and Kimi's polled
/// readings are hard-coded to `allowed` — so neither can ever reach `blocked`,
/// whatever its percentages say. A plan on one of them is never a switch
/// target, because moving a limited session onto a plan that cannot report
/// being spent is moving it somewhere nothing will ever rescue it from again.
///
/// Kimi keeps its percentage. The poll is real and deleting the figure would
/// throw away the only information there is; what the figure cannot do is
/// become a refusal.
pub fn can_report_limits(agent: Agent) -> bool {
    match agent {
        Agent::ClaudeCode | Agent::Codex => true,
        // pi cannot report a plan limit, and in Phase 0 there is no plan to
        // report: a key has no window to run out of. It can refuse — a
        // provider answers 429 — but a refusal is not a window, and this field
        // is the question "will something here ever say you are spent".
        Agent::KimiCode | Agent::CursorAgent | Agent::Pi | Agent::Shell => false,
    }
}

/// One window of one plan, as a provider last described it.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// `five_hour`, `seven_day`, `month`, `account`, … — whatever the provider
    /// named it, spelled the way `agent_account_limits` stores it.
    pub scope: String,
    /// `allowed`, `reached`, `blocked`, `rejected`.
    pub status: String,
    /// How much of it is gone. `None` where the provider does not say.
    pub used_percent: Option<f32>,
    /// Unix seconds, where there is one.
    pub resets_at: Option<i64>,
    /// When this was heard. Unix seconds.
    pub observed_at: i64,
}

impl Window {
    /// How long this window covers, from its name.
    ///
    /// The one place a window's name becomes a duration. `None` for a name
    /// that does not carry one — `account`, `primary`, anything a future
    /// provider invents — and an unnamed length cannot be stale, because there
    /// is nothing to measure the age against.
    ///
    /// Both spellings, because both are in the database: Claude Code and Kimi
    /// write `five_hour` and `seven_day`, and Codex derives `5_hour` and
    /// `7_day` from the minutes it reports.
    pub fn covers(&self) -> Option<i64> {
        const HOUR: i64 = 3_600;
        const DAY: i64 = 24 * HOUR;
        let (count, unit) = self.scope.split_once('_')?;
        let count: i64 = match count {
            "one" => 1,
            "two" => 2,
            "three" => 3,
            "four" => 4,
            "five" => 5,
            "six" => 6,
            "seven" => 7,
            digits => digits.parse().ok()?,
        };
        Some(
            count
                * match unit {
                    "minute" => 60,
                    "hour" => HOUR,
                    "day" => DAY,
                    _ => return None,
                },
        )
    }

    /// Whether this reading is older than the window it describes.
    ///
    /// **Relative to the window, never a fixed number of minutes.** A seven-day
    /// reading taken this morning still describes the week; a five-hour reading
    /// taken this morning may describe a window that has since reset twice.
    pub fn stale_at(&self, now: i64) -> bool {
        match self.covers() {
            Some(covers) => now.saturating_sub(self.observed_at) > covers,
            None => false,
        }
    }
}

/// One plan, with everything the ranking needs to know about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub account_id: String,
    pub engine: Agent,
    pub windows: Vec<Window>,
}

impl Plan {
    /// Whether the provider is refusing this plan right now.
    ///
    /// **`quota::blocked` and nothing wider.** A meter at 100% (`reached`) is
    /// not a refusal and this must never come to think it is — the server's
    /// definition is that only an explicit refusal stops an agent, and a full
    /// window keeps running.
    ///
    /// A reset that has already passed un-refuses it: the window the provider
    /// refused on has turned over, so the refusal describes a state that is
    /// gone.
    pub fn refusing(&self, now: i64) -> bool {
        self.windows.iter().any(|w| {
            crate::quota::blocked(&w.status) && w.resets_at.is_none_or(|resets| resets > now)
        })
    }

    /// Whether this plan can ever be a switch target.
    ///
    /// The single predicate behind the prototype's `Not switched to` group, so
    /// a client never re-derives it from a status and an engine name.
    pub fn switchable(&self, now: i64) -> bool {
        can_report_limits(self.engine) && !self.refusing(now)
    }

    /// The window that decides when this plan stops: the fullest one.
    ///
    /// A plan with a 5-hour window at 90% and a 7-day one at 10% stops in the
    /// next few hours, and it is the 90% that says so. Ties go to the window
    /// that resets soonest, so the answer does not depend on map order.
    ///
    /// `None` when no window carries a figure, which is a plan nothing has run
    /// on recently rather than a plan with nothing left.
    pub fn binding(&self) -> Option<&Window> {
        self.windows
            .iter()
            .filter(|w| w.used_percent.is_some())
            .max_by(|a, b| {
                let fullness = |w: &Window| w.used_percent.unwrap_or(0.0);
                fullness(a)
                    .total_cmp(&fullness(b))
                    // Reversed, so that the window resetting *soonest* is
                    // the one `max_by` keeps: `soonest` orders sooner as
                    // smaller, and a window naming no reset sorts last.
                    .then_with(|| soonest(b.resets_at).cmp(&soonest(a.resets_at)))
            })
    }

    /// How much of the binding window is left, as a fraction of one.
    ///
    /// `None` where nothing reports a figure.
    fn headroom(&self) -> Option<f32> {
        self.binding()
            .and_then(|w| w.used_percent)
            .map(|used| (100.0 - used.clamp(0.0, 100.0)) / 100.0)
    }
}

/// A reset time ordered so that *sooner is smaller*, with "never" worst.
///
/// A plan that names no reset sorts behind every plan that does: "it comes
/// back at some point" is not an answer anybody can wait on.
fn soonest(at: Option<i64>) -> i64 {
    at.unwrap_or(i64::MAX)
}

/// The plans worth moving onto, best first.
///
/// `leaving` is the plan being switched away from — the engine it runs is what
/// "same provider first" is measured against. `None` for a session with no
/// account pinned, in which case nothing has an affinity and the rest of the
/// order decides.
///
/// Excluded plans are **absent from the result**, not at the end of it. A
/// caller cannot accidentally fall through to one, which is the whole reason
/// this returns a shorter list rather than a sorted one.
pub fn rank<'a>(candidates: &'a [Plan], leaving: Option<&Plan>, now: i64) -> Vec<&'a Plan> {
    let mut out: Vec<&Plan> = candidates
        .iter()
        .filter(|p| leaving.is_none_or(|from| from.account_id != p.account_id))
        .filter(|p| p.switchable(now))
        .collect();
    out.sort_by(|a, b| key(a, leaving, now).cmp(&key(b, leaving, now)));
    out
}

/// Where one plan sorts. Smaller is better, so this reads in the order the
/// documentation states the rules.
///
/// **Total**, which the account id on the end is there for and nothing else.
/// Two plans can be equal in all four stated dimensions — two fresh plans on
/// one engine with identical readings is an ordinary thing for somebody with
/// two subscriptions to have — and a comparison that fell through to
/// "whichever the database returned first" would make the switcher pick
/// differently run to run for no reason anybody could see.
fn key<'a>(plan: &'a Plan, leaving: Option<&Plan>, now: i64) -> (u8, u8, i64, i64, &'a str) {
    let same_provider = leaving.is_some_and(|from| from.engine == plan.engine);
    let stale = plan.binding().is_some_and(|w| w.stale_at(now));
    (
        // 1. The same engine first.
        u8::from(!same_provider),
        // 2. A stale reading below every fresh one. Above the headroom
        //    comparison, because a figure we no longer believe must not be
        //    allowed to win on being large.
        u8::from(stale),
        // 3. Most room left in the binding window. Negated so that more room
        //    sorts first, and in tenths of a per cent — the precision the
        //    column keeps — so that two readings the provider calls equal are
        //    equal here and fall through to the tie-break below.
        //
        //    A plan with no figure at all sorts as if the window were empty:
        //    unknown is not spent, and a plan nothing has run on for a week is
        //    exactly the one this feature exists to reach for.
        -((plan.headroom().unwrap_or(1.0) * 1000.0).round() as i64),
        // 4. Then the soonest reset.
        soonest(plan.binding().and_then(|w| w.resets_at)),
        // And then something arbitrary but fixed, so the answer is the same
        // every time it is asked.
        plan.account_id.as_str(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;
    const HOUR: i64 = 3_600;
    const DAY: i64 = 24 * HOUR;

    fn w(scope: &str, status: &str, used: Option<f32>, resets: Option<i64>, age: i64) -> Window {
        Window {
            scope: scope.into(),
            status: status.into(),
            used_percent: used,
            resets_at: resets,
            observed_at: NOW - age,
        }
    }

    fn plan(id: &str, engine: Agent, windows: Vec<Window>) -> Plan {
        Plan {
            account_id: id.into(),
            engine,
            windows,
        }
    }

    /// A fresh, healthy Claude plan with the headroom given.
    fn claude(id: &str, used: f32) -> Plan {
        plan(
            id,
            Agent::ClaudeCode,
            vec![w("five_hour", "allowed", Some(used), Some(NOW + HOUR), 60)],
        )
    }

    fn ids(found: Vec<&Plan>) -> Vec<&str> {
        found.iter().map(|p| p.account_id.as_str()).collect()
    }

    /// **Every rule and every tie-break, one row each.**
    ///
    /// Table-driven because the ranking is one function of one input, and
    /// because a rule that is only exercised through the rule above it is a
    /// rule nobody has actually tested.
    #[test]
    fn the_ranking_is_exactly_what_the_specification_says() {
        let codex = |id: &str, used: f32| {
            plan(
                id,
                Agent::Codex,
                vec![w("5_hour", "allowed", Some(used), Some(NOW + HOUR), 60)],
            )
        };

        /// One row: why it is here, the plans offered, the plan being left,
        /// and the answer in order.
        type Case<'a> = (&'a str, Vec<Plan>, Option<Plan>, Vec<&'a str>);

        let cases: Vec<Case> = vec![
            (
                "a plan whose provider is refusing is excluded outright, not ranked low",
                vec![
                    plan(
                        "refusing",
                        Agent::ClaudeCode,
                        vec![w(
                            "five_hour",
                            "rejected",
                            Some(100.0),
                            Some(NOW + HOUR),
                            60,
                        )],
                    ),
                    claude("spare", 50.0),
                ],
                None,
                vec!["spare"],
            ),
            (
                "and `blocked` is the same refusal under its other name",
                vec![
                    plan(
                        "refusing",
                        Agent::ClaudeCode,
                        vec![w("five_hour", "blocked", None, None, 60)],
                    ),
                    claude("spare", 50.0),
                ],
                None,
                vec!["spare"],
            ),
            (
                "a full window is not a refusal: `reached` stays a candidate",
                vec![
                    plan(
                        "full",
                        Agent::ClaudeCode,
                        vec![w("five_hour", "reached", Some(100.0), Some(NOW + HOUR), 60)],
                    ),
                    claude("roomy", 50.0),
                ],
                None,
                vec!["roomy", "full"],
            ),
            (
                "a refusal whose window has already reset is not a refusal any more",
                vec![plan(
                    "reset",
                    Agent::ClaudeCode,
                    vec![w("five_hour", "rejected", Some(100.0), Some(NOW - 1), 60)],
                )],
                None,
                vec!["reset"],
            ),
            (
                "an engine that cannot report a limit is never a target",
                vec![
                    plan(
                        "kimi",
                        Agent::KimiCode,
                        vec![w("five_hour", "allowed", Some(1.0), Some(NOW + HOUR), 60)],
                    ),
                    plan("cursor", Agent::CursorAgent, vec![]),
                    claude("claude", 99.0),
                ],
                None,
                // Kimi has the most headroom by far and still loses, because
                // it is excluded rather than ranked.
                vec!["claude"],
            ),
            (
                "the same provider comes first, whatever the headroom says",
                vec![codex("codex-roomy", 1.0), claude("claude-tight", 95.0)],
                Some(claude("leaving", 100.0)),
                vec!["claude-tight", "codex-roomy"],
            ),
            (
                "within one provider, most room left in the binding window",
                vec![
                    claude("tight", 90.0),
                    claude("roomy", 10.0),
                    claude("mid", 50.0),
                ],
                Some(claude("leaving", 100.0)),
                vec!["roomy", "mid", "tight"],
            ),
            (
                "the binding window is the fullest one, not the shortest",
                vec![
                    // Its 7-day window is nearly spent, so that is what
                    // decides — reading only the 5-hour one would call this
                    // the roomiest plan here.
                    plan(
                        "spent-week",
                        Agent::ClaudeCode,
                        vec![
                            w("five_hour", "allowed", Some(2.0), Some(NOW + HOUR), 60),
                            w("seven_day", "allowed", Some(96.0), Some(NOW + DAY), 60),
                        ],
                    ),
                    plan(
                        "even",
                        Agent::ClaudeCode,
                        vec![
                            w("five_hour", "allowed", Some(40.0), Some(NOW + HOUR), 60),
                            w("seven_day", "allowed", Some(40.0), Some(NOW + DAY), 60),
                        ],
                    ),
                ],
                None,
                vec!["even", "spent-week"],
            ),
            (
                "equal headroom is broken by the soonest reset",
                vec![
                    plan(
                        "later",
                        Agent::ClaudeCode,
                        vec![w(
                            "five_hour",
                            "allowed",
                            Some(50.0),
                            Some(NOW + 4 * HOUR),
                            60,
                        )],
                    ),
                    plan(
                        "sooner",
                        Agent::ClaudeCode,
                        vec![w("five_hour", "allowed", Some(50.0), Some(NOW + HOUR), 60)],
                    ),
                ],
                None,
                vec!["sooner", "later"],
            ),
            (
                "a plan that names no reset sorts behind one that does",
                vec![
                    plan(
                        "never",
                        Agent::ClaudeCode,
                        vec![w("five_hour", "allowed", Some(50.0), None, 60)],
                    ),
                    plan(
                        "sometime",
                        Agent::ClaudeCode,
                        vec![w(
                            "five_hour",
                            "allowed",
                            Some(50.0),
                            Some(NOW + 9 * HOUR),
                            60,
                        )],
                    ),
                ],
                None,
                vec!["sometime", "never"],
            ),
            (
                "a stale reading ranks below a fresh one, however good it looks",
                vec![
                    plan(
                        "stale-and-empty",
                        Agent::ClaudeCode,
                        // Six hours old on a five-hour window: that window has
                        // reset since, and 0% is a figure about a window that
                        // no longer exists.
                        vec![w(
                            "five_hour",
                            "allowed",
                            Some(0.0),
                            Some(NOW + HOUR),
                            6 * HOUR,
                        )],
                    ),
                    claude("fresh-and-busy", 85.0),
                ],
                None,
                vec!["fresh-and-busy", "stale-and-empty"],
            ),
            (
                "staleness is relative to the window: seven days of slack on a weekly one",
                vec![
                    plan(
                        "weekly-fresh-enough",
                        Agent::ClaudeCode,
                        // Six hours old on a seven-day window is current.
                        vec![w(
                            "seven_day",
                            "allowed",
                            Some(5.0),
                            Some(NOW + DAY),
                            6 * HOUR,
                        )],
                    ),
                    claude("hourly-fresh", 50.0),
                ],
                None,
                vec!["weekly-fresh-enough", "hourly-fresh"],
            ),
            (
                "and the same six hours on a five-hour window is not",
                vec![
                    plan(
                        "hourly-stale",
                        Agent::ClaudeCode,
                        vec![w(
                            "five_hour",
                            "allowed",
                            Some(5.0),
                            Some(NOW + HOUR),
                            6 * HOUR,
                        )],
                    ),
                    claude("hourly-fresh", 50.0),
                ],
                None,
                vec!["hourly-fresh", "hourly-stale"],
            ),
            (
                "Codex's own spelling of the two windows is read the same way",
                vec![
                    plan(
                        "codex-stale",
                        Agent::Codex,
                        vec![w(
                            "5_hour",
                            "allowed",
                            Some(0.0),
                            Some(NOW + HOUR),
                            6 * HOUR,
                        )],
                    ),
                    plan(
                        "codex-fresh",
                        Agent::Codex,
                        vec![w("5_hour", "allowed", Some(80.0), Some(NOW + HOUR), 60)],
                    ),
                ],
                None,
                vec!["codex-fresh", "codex-stale"],
            ),
            (
                "a plan nothing has ever run on is unknown, not spent",
                vec![
                    plan("never-used", Agent::ClaudeCode, vec![]),
                    claude("busy", 70.0),
                ],
                None,
                vec!["never-used", "busy"],
            ),
            (
                "the plan being left is never its own answer",
                vec![claude("leaving", 10.0), claude("other", 90.0)],
                Some(claude("leaving", 10.0)),
                vec!["other"],
            ),
            (
                "nothing switchable is an empty answer, not a desperate one",
                vec![plan(
                    "kimi",
                    Agent::KimiCode,
                    vec![w("five_hour", "allowed", Some(0.0), None, 60)],
                )],
                Some(claude("leaving", 100.0)),
                vec![],
            ),
        ];

        for (why, candidates, leaving, expected) in cases {
            assert_eq!(
                ids(rank(&candidates, leaving.as_ref(), NOW)),
                expected,
                "{why}"
            );
        }
    }

    /// The order is total: the same set in any starting order gives the same
    /// answer.
    ///
    /// A comparison that falls through to "whichever came first" would pass
    /// every row above and still make the switcher pick differently depending
    /// on what the database happened to return.
    #[test]
    fn the_ranking_does_not_depend_on_the_order_it_was_given() {
        let candidates = vec![
            claude("a", 50.0),
            claude("b", 50.0),
            plan(
                "c",
                Agent::Codex,
                vec![w("5_hour", "allowed", Some(50.0), Some(NOW + HOUR), 60)],
            ),
            plan("d", Agent::ClaudeCode, vec![]),
        ];
        let leaving = claude("leaving", 100.0);
        let forwards = ids(rank(&candidates, Some(&leaving), NOW));
        let mut backwards_input = candidates.clone();
        backwards_input.reverse();
        let backwards = ids(rank(&backwards_input, Some(&leaving), NOW));
        assert_eq!(forwards, backwards, "{forwards:?} vs {backwards:?}");
    }

    /// `can_report_limits` is a fact about the engine, not about what it has
    /// said lately — and the two that cannot are permanent.
    #[test]
    fn three_engines_can_never_report_a_limit() {
        assert!(can_report_limits(Agent::ClaudeCode));
        assert!(can_report_limits(Agent::Codex));
        assert!(!can_report_limits(Agent::KimiCode));
        assert!(!can_report_limits(Agent::CursorAgent));
        // pi can be refused by a provider, which is not the same thing as
        // reporting a window — and a key has no window to report.
        assert!(!can_report_limits(Agent::Pi));

        // Kimi reports real percentages and is still never a target. Both
        // halves matter: the figure is kept because the poll is real, and the
        // plan is excluded because the figure can never become a refusal.
        let kimi = plan(
            "kimi",
            Agent::KimiCode,
            vec![w("five_hour", "allowed", Some(12.5), Some(NOW + HOUR), 60)],
        );
        assert_eq!(kimi.binding().unwrap().used_percent, Some(12.5));
        assert!(!kimi.switchable(NOW));
        assert!(!kimi.refusing(NOW), "it is not refusing; it simply cannot");
    }

    #[test]
    fn a_window_knows_how_long_it_covers() {
        for (scope, covers) in [
            ("five_hour", Some(5 * HOUR)),
            ("seven_day", Some(7 * DAY)),
            ("5_hour", Some(5 * HOUR)),
            ("7_day", Some(7 * DAY)),
            ("60_minute", Some(60 * 60)),
            // Nothing in the name says how long, so nothing can be called
            // stale by it.
            ("account", None),
            ("primary", None),
            ("month", None),
        ] {
            assert_eq!(
                w(scope, "allowed", None, None, 0).covers(),
                covers,
                "{scope}"
            );
        }
        assert!(
            !w("account", "allowed", Some(1.0), None, 400 * DAY).stale_at(NOW),
            "a window with no stated length cannot be stale"
        );
    }
}
