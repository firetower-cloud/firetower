//! What a GitHub trigger watches, and what makes a stored config legible.
//!
//! A trigger is a schedule whose cause is a merge rather than a clock, so
//! everything about it that is not the cause is already decided by
//! [`super`]. What is left is three facts — which repository, which event,
//! which branch — and the discipline that `schedule_triggers.config` is
//! **validated on write by this module and never read as a bag**, exactly as
//! the cron config is.
//!
//! **Host-neutral in shape.** GitLab and Gitea are further kinds beside
//! `github` rather than a host name inside one config, so nothing here names
//! GitHub in a field: a repository has a numeric id and a display name on all
//! three, and the event is Firetower's word rather than the host's. What is
//! per-host is verification, which is why the kind exists at all.
//!
//! **The repository is its numeric id, not `owner/name`.** A repository can
//! be renamed, and GitHub addresses a hook by repository id, so delivery
//! survives the rename and the row updates its name. A config keyed on the
//! slug would make a rename indistinguishable from a deletion, and the screen
//! would draw a working trigger as a broken one.
//!
//! The name is carried beside the id because every screen that draws a
//! repository draws its name, and because it is the thing a rename updates —
//! the same reason `ScheduleCheckout` carries a slug beside its id.

use serde::{Deserialize, Serialize};

/// Why a config was refused, in the words the form shows.
///
/// `roles::Refused` and `cadence::Refused` are the same shape for the same
/// reason: a validator that returns a reason a person can read is the only
/// kind a form can use, and a shared error type across three unrelated
/// validators would be one vocabulary pretending to cover three.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// The repository a trigger watches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    /// The host's own id for it. What a hook is addressed by, and what a
    /// rename does not change.
    pub id: i64,
    /// `owner/name`, for a screen. **Not an identity**: it is read for
    /// display and rewritten when the host says it changed.
    pub name: String,
}

/// What Firetower starts a run for.
///
/// One, and the list is short on purpose rather than on schedule. Only
/// write-gated transitions are here: each requires commit access to cause, so
/// a trigger cannot be fired by anybody who can open a pull request or name a
/// branch. `push` and `workflow_run` are the next two and are a later pass;
/// the events anybody can author are out until there is an authorisation
/// model for untrusted authors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// A pull request closed with its merge gone through.
    PullRequestMerged,
}

impl Event {
    /// What the config stores.
    ///
    /// Exhaustive, for `schedules::kind_name`'s reason: a `_` arm would
    /// compile the day `push` is added and store it as something else.
    pub fn stored(self) -> &'static str {
        match self {
            Self::PullRequestMerged => "pull_request_merged",
        }
    }

    /// Which event a stored name means, or `None` for one this build does not
    /// have.
    fn of(stored: &str) -> Option<Self> {
        match stored {
            "pull_request_merged" => Some(Self::PullRequestMerged),
            _ => None,
        }
    }
}

/// What one GitHub trigger watches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watching {
    pub repo: Repository,
    pub event: Event,
    /// The branch a merge has to land on. `None` is every branch.
    ///
    /// Absent rather than `"*"`: a wildcard is a pattern language the moment
    /// it appears, with somebody having to learn what escapes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

impl Watching {
    /// What the trigger's `config` column holds.
    pub fn config(&self) -> serde_json::Value {
        serde_json::json!({
            "repo": { "id": self.repo.id, "name": self.repo.name },
            "event": self.event.stored(),
            "base": self.base,
        })
    }

    /// Read a stored config, field by field, refusing with a reason.
    ///
    /// **This is the validator, and it is the only way in.** There is no
    /// `serde_json::from_value` on the whole object anywhere: a derived
    /// deserialiser would accept a repository id of zero and a blank branch,
    /// and would report a failure in serde's words rather than in a sentence
    /// somebody can act on.
    pub fn read(config: &serde_json::Value) -> Result<Self, Refused> {
        let repo = config.get("repo");
        let id = repo.and_then(|r| r.get("id")).and_then(|v| v.as_i64());
        let Some(id) = id.filter(|id| *id > 0) else {
            return Err(Refused(
                "A trigger needs the repository's GitHub id, not just its name. The id is what \
                 survives a rename."
                    .into(),
            ));
        };
        let name = repo
            .and_then(|r| r.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();

        let named = config
            .get("event")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let Some(event) = Event::of(named) else {
            // Their own words back, because the thing to correct is the thing
            // they sent. `cadence::Clock::of` does the same for a cron
            // expression.
            return Err(Refused(format!(
                "{named} is not an event Firetower starts a run for. The only one today is a \
                 pull request being merged."
            )));
        };

        // Absent is every branch; present and blank is a mistake somebody
        // made, and the two must not collapse into each other.
        let base = match config.get("base") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => {
                let branch = v.as_str().unwrap_or_default().trim();
                if branch.is_empty() {
                    return Err(Refused(
                        "A branch cannot be blank. Leave it out to watch every branch.".into(),
                    ));
                }
                Some(branch.to_string())
            }
        };

        Ok(Self {
            repo: Repository { id, name },
            event,
            base,
        })
    }

    /// The same, for a reader that has to tolerate a config it cannot read.
    ///
    /// **A downgrade reads rows a newer build wrote.** A trigger whose event
    /// this build does not have must be stepped over with a log line rather
    /// than refused — `providers.rs` does this for an unknown git host, and
    /// `schedules::kind_of` for an unknown trigger kind. Refusing would take
    /// a whole schedule off the screen because one trigger on it came from
    /// the future.
    pub fn of(config: &serde_json::Value) -> Option<Self> {
        Self::read(config).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config survives being written and read back.
    ///
    /// The round trip rather than the shape, because what matters is that the
    /// two halves agree — a key renamed on one side only is the failure that
    /// presents as a trigger that silently stops matching anything.
    #[test]
    fn a_config_reads_back_as_what_was_written() {
        let watching = Watching {
            repo: Repository {
                id: 1_296_269,
                name: "firetower-cloud/firetower".into(),
            },
            event: Event::PullRequestMerged,
            base: Some("main".into()),
        };
        assert_eq!(Watching::read(&watching.config()).unwrap(), watching);
    }

    /// Every branch is the absence of a branch, and it round-trips as one.
    #[test]
    fn no_branch_means_every_branch() {
        let watching = Watching {
            repo: Repository {
                id: 1_296_269,
                name: "firetower-cloud/firetower".into(),
            },
            event: Event::PullRequestMerged,
            base: None,
        };
        let stored = watching.config();
        assert_eq!(Watching::read(&stored).unwrap().base, None);
        // Null rather than a missing key is also every branch: the column is
        // written by `config()` above, and `serde_json::json!` renders `None`
        // as `null`.
        assert_eq!(stored.get("base"), Some(&serde_json::Value::Null));
    }

    /// **The repository is the id.** A config carrying only the slug is
    /// refused rather than accepted and resolved later, because the resolution
    /// is exactly what a rename breaks.
    #[test]
    fn a_repository_named_but_not_identified_is_refused() {
        let config = serde_json::json!({
            "repo": { "name": "firetower-cloud/firetower" },
            "event": "pull_request_merged",
        });
        assert!(Watching::read(&config).is_err());
    }

    /// An event this build does not have is refused on write and stepped over
    /// on read. Both halves, because they are different answers to one input
    /// and the pair is the whole of the downgrade story.
    #[test]
    fn an_event_this_build_does_not_have_is_refused_on_write_and_skipped_on_read() {
        let config = serde_json::json!({
            "repo": { "id": 1, "name": "a/b" },
            "event": "workflow_run_failed",
        });
        let refused = Watching::read(&config).unwrap_err();
        assert!(
            refused.0.contains("workflow_run_failed"),
            "the refusal says which event it was: {}",
            refused.0
        );
        assert!(Watching::of(&config).is_none());
    }

    /// A blank branch is a mistake, and it is not the same as no branch.
    #[test]
    fn a_blank_branch_is_not_every_branch() {
        let config = serde_json::json!({
            "repo": { "id": 1, "name": "a/b" },
            "event": "pull_request_merged",
            "base": "   ",
        });
        assert!(Watching::read(&config).is_err());
    }
}
