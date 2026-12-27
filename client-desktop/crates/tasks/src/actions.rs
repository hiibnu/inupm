//! What can be done with a task that needs more than its page: a dialog, an
//! offer to undo it, or another task to go to.

use inupm_domain::{Capability, ProjectId, Task, Workspace};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskAction {
    /// Choose who works on it with its owner.
    Helpers,
    /// Tie it to another task.
    Relate,
    /// Make it part of another task.
    Join,
    /// Make it a task of its own.
    Leave,
    MoveTo(ProjectId),
    Duplicate,
    DuplicateWithParts,
    /// Keep it as a start for others like it.
    SaveAsTemplate,
    /// Ask who should see it.
    Share,
    /// Ask people to agree to something for it.
    AskApproval,
    Delete,
}

impl TaskAction {
    /// Turns a part into a task of its own, and any other task into a part.
    pub fn toggle_whole(task: &Task, data: &Workspace) -> Self {
        if data.parent_of(task.id).is_some() {
            Self::Leave
        } else {
            Self::Join
        }
    }

    /// Whether the place that keeps the workspace knows of it.
    pub fn is_offered(self, data: &Workspace) -> bool {
        data.offers(match self {
            Self::Delete => Capability::Tasks,
            Self::Share => Capability::TaskLinks,
            Self::AskApproval => Capability::Approvals,
            Self::Duplicate | Self::DuplicateWithParts | Self::SaveAsTemplate => {
                Capability::Templates
            }
            _ => Capability::TaskDetails,
        })
    }

    /// Whether the action is only for tasks that others may see.
    pub fn needs_others(self) -> bool {
        matches!(self, Self::Helpers | Self::Share | Self::AskApproval)
    }

    /// Whether the action leaves the task as it is, so that it also works in an
    /// archived project.
    pub fn only_reads(self) -> bool {
        self == Self::Share
    }

    /// The ways to copy a task, with their names.
    pub fn copies(task: &Task, data: &Workspace) -> Vec<(Self, &'static str)> {
        let mut copies = vec![(Self::Duplicate, "task.duplicate")];
        if data.subtasks(task.id).next().is_some() {
            copies.push((Self::DuplicateWithParts, "task.duplicate_whole"));
        }
        copies.retain(|(copy, _)| copy.is_offered(data));
        copies
    }
}
