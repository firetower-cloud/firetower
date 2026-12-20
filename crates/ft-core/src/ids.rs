//! Identifiers.
//!
//! ULIDs rather than UUIDs, so `ORDER BY id` is chronological and an id in a log
//! line sorts next to the ones around it.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use utoipa::ToSchema;

macro_rules! id_type {
    ($name:ident, $prefix:literal, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Mint a new one.
            pub fn new() -> Self {
                Self(format!(
                    "{}_{}",
                    $prefix,
                    ulid::Ulid::new().to_string().to_lowercase()
                ))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Wrap a string that came from the database or the wire.
            pub fn from_stored(s: impl Into<String>) -> Self {
                Self(s.into())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = std::convert::Infallible;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Ok(Self(s.to_string()))
            }
        }

        impl From<$name> for String {
            fn from(v: $name) -> String {
                v.0
            }
        }
    };
}

id_type!(
    SessionId,
    "s",
    "Identifies a session — the unit of work you talk to."
);
id_type!(
    WorkspaceId,
    "w",
    "Identifies a workspace — the compute a session runs on."
);
id_type!(HostId, "h", "Identifies a host.");
id_type!(
    DeliveryId,
    "d",
    "Identifies a result held for a lead session until it is between turns."
);
id_type!(
    ActId,
    "act",
    "Identifies one thing somebody did in a session — an approval answered, \
     a turn sent — for conversations with more than one person in them."
);
id_type!(
    RoleId,
    "role",
    "Identifies a role — a saved kind of agent a lead can start."
);
id_type!(RepoId, "r", "Identifies a connected repository.");
id_type!(UserId, "u", "Identifies someone who can sign in.");
id_type!(
    InvitationId,
    "inv",
    "Identifies an invitation — a standing offer of membership to whoever proves they hold an address."
);
id_type!(OrgId, "o", "Identifies an organisation.");
id_type!(TeamId, "t", "Identifies a team — a named group of people.");
id_type!(
    DirectoryId,
    "d",
    "Identifies a directory — the things a grant is held over."
);
id_type!(
    ProjectId,
    "p",
    "Identifies a project — what a workspace belongs with, as against who can reach it."
);
id_type!(
    EnvironmentId,
    "env",
    "Identifies an environment — what a session starts with, as against what it is and who can reach it."
);
id_type!(
    SkillId,
    "sk",
    "Identifies a skill — a folder of instructions an agent loads when it needs one."
);
id_type!(
    MarketId,
    "mkt",
    "Identifies a marketplace — a repository of plugins somebody added."
);
id_type!(
    SkillVersionId,
    "skv",
    "Identifies one version of a skill. Append-only: a session pins one."
);
id_type!(
    ScheduleId,
    "sch",
    "Identifies a schedule — a durable authorization to start an agent with nobody present."
);
id_type!(
    TriggerId,
    "trg",
    "Identifies one trigger on a schedule. A cron today; a webhook or an API call later."
);
id_type!(
    ScheduleRunId,
    "run",
    "Identifies one occurrence of a schedule. Append-only: the history outlives the workspace."
);
id_type!(
    ArtifactId,
    "ar",
    "Identifies an artifact — a page an agent published for somebody to look at."
);
id_type!(
    ArtifactVersionId,
    "arv",
    "Identifies one version of an artifact. Append-only: a note is anchored to one."
);

id_type!(
    AgentTeamId,
    "team",
    "Identifies an agent team — a lead profile and the tree of positions under it."
);
id_type!(
    PositionId,
    "pos",
    "Identifies one position in an agent team: a profile, where it sits, and what is said to it there."
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_carry_their_prefix() {
        assert!(SessionId::new().as_str().starts_with("s_"));
        assert!(HostId::new().as_str().starts_with("h_"));
    }

    #[test]
    fn ids_sort_chronologically() {
        let first = SessionId::new();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let second = SessionId::new();
        assert!(first.as_str() < second.as_str());
    }

    #[test]
    fn ids_round_trip_through_storage() {
        let id = SessionId::new();
        assert_eq!(SessionId::from_stored(id.as_str()), id);
    }
}
