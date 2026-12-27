//! People who are called together under one name.

use serde::{Deserialize, Serialize};

use crate::{MemberId, TeamId};

/// Everyone in the workspace sees all teams. A deleted one is no record: its
/// name in old messages is only a word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub id: TeamId,
    /// Exactly as `channel_name` in the domain returns it.
    pub name: String,
    /// In the order they came. Also those who left the workspace, whom nobody
    /// reaches.
    pub members: Vec<MemberId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTeam {
    pub id: TeamId,
    pub name: String,
    /// At most [`limits::TEAM`](crate::limits::TEAM).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<MemberId>,
}
