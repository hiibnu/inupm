//! Who sees a project, and the one that only one person sees.

use crate::{MemberId, Permission, Project, ProjectId, Task, TaskId, Workspace};

impl Project {
    pub fn is_private(&self) -> bool {
        self.keeper.is_some()
    }
}

impl Workspace {
    /// The projects the current member may see, without those that are
    /// archived.
    pub fn projects(&self) -> Vec<&Project> {
        let projects = self.projects.iter();
        projects
            .filter(|project| !project.is_archived && self.can_see_project(project))
            .collect()
    }

    /// Also finds an archived one.
    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        let project = self.projects.iter().find(|project| project.id == id)?;
        self.can_see_project(project).then_some(project)
    }

    fn can_see_project(&self, project: &Project) -> bool {
        self.is_open_to(project, self.me)
    }

    /// Whether someone sees a project, as far as this copy can tell: a guest may
    /// see it through a channel that is not here.
    pub fn sees_project(&self, member: MemberId, id: ProjectId) -> bool {
        let mut projects = self.projects.iter();
        projects.any(|project| project.id == id && self.is_open_to(project, member))
    }

    fn is_open_to(&self, project: &Project, member: MemberId) -> bool {
        let is_in = project.members.contains(&member);
        self.would_see(project, member, (project.is_restricted, is_in))
    }

    /// Whether someone would see a project if it were restricted or not, and
    /// they a member of it or not. Section 117 of the architecture of the server
    /// has the same rule.
    pub fn would_see(
        &self,
        project: &Project,
        member: MemberId,
        (is_restricted, is_in): (bool, bool),
    ) -> bool {
        if let Some(keeper) = project.keeper {
            return keeper == member;
        }
        let access = self.access_of(member);
        let is_linked = || {
            let mut linked = self.conversations.iter();
            linked.any(|chat| chat.project == Some(project.id) && chat.members.contains(&member))
        };
        access.may(Permission::ManageMembers)
            || is_in
            || !is_restricted && (access.may(Permission::SeeOpenPlaces) || is_linked())
    }

    /// Whether only the current member sees a project.
    pub fn is_private(&self, id: ProjectId) -> bool {
        self.project(id).is_some_and(Project::is_private)
    }

    /// Whether only the current member sees a task.
    pub fn is_private_task(&self, id: TaskId) -> bool {
        self.task(id)
            .is_some_and(|task| self.is_private(task.project))
    }

    /// Whether someone can hold a task or do a part of it.
    pub fn can_work_on(&self, id: TaskId, member: MemberId) -> bool {
        let sees_it = || {
            let task = self.tasks.get(&id);
            task.is_some_and(|task| self.sees_project(member, task.project))
        };
        self.is_active(member) && (member == self.me || sees_it())
    }

    /// Whether nobody else had to do with a task and its parts, so that hiding
    /// it takes nothing away from them.
    pub fn can_be_private(&self, id: TaskId) -> bool {
        // Most of this may not be here. Only the server knows all of it.
        let is_told = |task: &Task| {
            self.is_on_server()
                .then(|| task.told.as_ref().is_some_and(|it| it.is_only_mine))
        };
        let is_untouched = |task: &Task| {
            task.history.iter().all(|change| change.by == self.me)
                && task.files.iter().all(|it| it.by == self.me)
                && task.comments.iter().all(|it| {
                    let mut reactions = it.reactions.iter().flat_map(|it| &it.by);
                    it.author == self.me && reactions.all(|by| *by == self.me)
                })
                && !self.is_talked_about(task.id)
        };
        let is_own = |task: &Task| {
            let mut people = [task.owner].into_iter().chain(task.helpers());
            people.all(|person| person == self.me)
                && task.steps.iter().all(|step| {
                    let owner = step.owner;
                    owner.is_none_or(|owner| owner == self.me)
                })
                && is_told(task).unwrap_or_else(|| is_untouched(task))
                && self.relations(task.id).is_empty()
                && self.approvals_on(task.id).is_empty()
        };
        self.task(id).is_some_and(is_own) && self.subtasks(id).all(is_own)
    }

    /// Whether two tasks may name each other. Everyone would read the name of a
    /// private task on one that is not.
    pub(crate) fn may_meet(&self, id: TaskId, other: TaskId) -> bool {
        self.is_private_task(id) == self.is_private_task(other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConversationId, Destination, Query, ReactionKind, Relation, TaskDraft, mock};

    const PERSONAL: ProjectId = ProjectId(4);
    const PORTAL: ProjectId = ProjectId(1);
    const LAUNCH: ConversationId = ConversationId(1);
    const RANI: MemberId = MemberId(2);
    const TEAM_TASK: TaskId = TaskId(214);

    fn add(workspace: &mut Workspace, project: ProjectId, owner: MemberId) -> TaskId {
        let draft = TaskDraft {
            title: "Zirkonium".into(),
            ..TaskDraft::blank(project, owner)
        };
        workspace.create_task(&draft).expect("a title")
    }

    #[test]
    fn nobody_else_finds_a_private_task() {
        let mut workspace = mock::workspace();
        let id = add(&mut workspace, PERSONAL, RANI);
        let me = workspace.me();
        // It belongs to whoever keeps the project, whatever the form said.
        assert_eq!(workspace.task(id).map(|task| task.owner), Some(me));
        let query = Query::new("zirkonium");
        assert_eq!(workspace.search(&query, 5).len(), 1);

        workspace.me = RANI;
        assert!(workspace.task(id).is_none());
        assert!(workspace.tasks().all(|task| task.id != id));
        assert_eq!(workspace.search(&query, 5), []);
        assert!(workspace.project(PERSONAL).is_none());
        assert!(workspace.projects().iter().all(|it| it.id != PERSONAL));
    }

    #[test]
    fn a_private_task_reaches_nobody() {
        let mut workspace = mock::workspace();
        let me = workspace.me();
        let id = add(&mut workspace, PERSONAL, me);
        workspace.add_step(id, "Satu");
        let step = workspace.task(id).expect("it exists").steps[0].id;
        assert!(!workspace.set_task_owner(id, RANI));
        assert!(!workspace.set_helpers(id, &[RANI]));
        assert!(!workspace.set_step_owner(id, step, Some(RANI)));
        assert!(workspace.set_step_owner(id, step, Some(me)));
        let to = Destination::Conversation(LAUNCH);
        assert!(workspace.share_task(id, to, "").is_none());
        let found = workspace.tasks_for(LAUNCH, &Query::new("zirkonium"));
        assert_eq!(found, []);
        let related = workspace.set_relation(TEAM_TASK, id, Some(Relation::Related));
        assert!(related.is_err());
        let wanted = workspace.possible_relations(TEAM_TASK, Relation::Related, &Query::default());
        assert!(!wanted.contains(&id));

        let other = add(&mut workspace, PERSONAL, me);
        assert!(
            workspace
                .set_relation(id, other, Some(Relation::Related))
                .is_ok()
        );
    }

    #[test]
    fn a_message_does_not_tell_about_a_private_task() {
        let mut workspace = mock::workspace();
        let message = workspace.post(LAUNCH, "Beli rompi").expect("sent");
        let some = add(&mut workspace, PORTAL, RANI);
        let some = workspace.task(some).expect("it exists");
        let draft = TaskDraft {
            title: "Beli rompi".into(),
            status: some.status,
            priority: some.priority,
            ..TaskDraft::blank(PERSONAL, some.owner)
        };
        let id = workspace.create_task_from(LAUNCH, message, &draft);
        let id = id.expect("a title");
        assert!(workspace.messages_about(id).is_empty());
        assert!(!workspace.link_task(LAUNCH, message, id));
        assert_eq!(
            workspace.message(LAUNCH, message).and_then(|it| it.task),
            None
        );
    }

    #[test]
    fn only_work_of_ones_own_becomes_private() {
        let mut workspace = mock::workspace();
        let me = workspace.me();
        assert!(!workspace.can_be_private(TEAM_TASK));
        assert!(workspace.move_to_project(TEAM_TASK, PERSONAL).is_none());

        let own = add(&mut workspace, PORTAL, me);
        assert!(workspace.can_be_private(own));
        let change = workspace
            .move_to_project(own, PERSONAL)
            .expect("it is mine");
        assert!(workspace.is_private_task(own));
        assert!(workspace.undo_place(&change));
        assert!(!workspace.is_private_task(own));

        // Whoever reacts took part.
        let liked = add(&mut workspace, PORTAL, me);
        assert!(workspace.comment(liked, "sudah"));
        let comment = workspace.task(liked).expect("it exists").comments[0].id;
        assert!(workspace.toggle_comment_reaction(liked, comment, ReactionKind::Agree));
        assert!(workspace.can_be_private(liked));
        assert!(workspace.react_comment_by(liked, comment, ReactionKind::Agree, RANI));
        assert!(!workspace.can_be_private(liked));

        // Someone else took part before the way back was used.
        let change = workspace
            .move_to_project(own, PERSONAL)
            .expect("it is mine");
        assert!(workspace.undo_place(&change));
        let hidden = add(&mut workspace, PERSONAL, me);
        let shown = workspace.move_to_project(hidden, PORTAL).expect("moved");
        assert!(workspace.set_helpers(hidden, &[RANI]));
        assert!(!workspace.undo_place(&shown));
        assert!(!workspace.is_private_task(hidden));
    }
}
