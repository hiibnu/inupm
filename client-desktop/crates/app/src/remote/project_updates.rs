//! What people said about how a project goes. Only whoever shows it holds it, and
//! it never goes into the workspace, which is written to the disk.

use gpui_kit::{Context, Task};
use inupm_domain::{ProjectId, WorkspaceId, real_time};
use inupm_protocol::{self as wire, IdMint, ProjectUpdateId, ProjectUpdates, SayUpdate, updates};

use super::{Failure, Remote, line::dice};

type Told = Task<Result<ProjectUpdates, Failure>>;

/// An ID for what is about to be said. Saying it again under the same one makes
/// no second update.
pub fn new_update() -> ProjectUpdateId {
    let mut mint = IdMint::default();
    mint.next(real_time(), u64::from(dice())).into()
}

impl Remote {
    /// The project as the server knows it. `of` is the workspace that somebody
    /// saw when they asked, and another one may be open by now.
    fn project_there(
        &self,
        of: WorkspaceId,
        project: ProjectId,
    ) -> Option<(wire::WorkspaceId, wire::ProjectId)> {
        let open = self.open_on_server();
        let open = open.filter(|it| WorkspaceId::from(*it) == of)?;
        Some((open, project.on_wire()?))
    }

    /// The newest ones, or those right before another one.
    pub fn ask_updates(
        &self,
        (of, project): (WorkspaceId, ProjectId),
        before: Option<ProjectUpdateId>,
        cx: &mut Context<Self>,
    ) -> Told {
        let Some((open, project)) = self.project_there(of, project) else {
            return Task::ready(Err(Failure::Unavailable));
        };
        self.get(&updates::updates(open, project, before), cx)
    }

    pub fn say_update(
        &self,
        (of, project): (WorkspaceId, ProjectId),
        id: ProjectUpdateId,
        said: &SayUpdate,
        cx: &mut Context<Self>,
    ) -> Told {
        let Some((open, project)) = self.project_there(of, project) else {
            return Task::ready(Err(Failure::Unavailable));
        };
        self.post(&updates::update(open, project, id), said, cx)
    }

    /// Takes one's own back, or brings it back.
    pub fn set_update_deleted(
        &self,
        (of, project): (WorkspaceId, ProjectId),
        id: ProjectUpdateId,
        is_deleted: bool,
        cx: &mut Context<Self>,
    ) -> Told {
        let Some((open, project)) = self.project_there(of, project) else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let path = if is_deleted {
            updates::update_delete(open, project, id)
        } else {
            updates::update_restore(open, project, id)
        };
        self.post(&path, &(), cx)
    }
}
