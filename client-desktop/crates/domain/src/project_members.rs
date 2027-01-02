//! Who works on a project, and whether only they see it.

use std::collections::BTreeSet;

use crate::{Capability, MemberId, Permission, ProjectId, TaskStatus, Workspace};

impl Workspace {
    /// Whether the current member may say who works on a project, and whether only
    /// they see it.
    pub fn can_set_project_members(&self, id: ProjectId) -> bool {
        self.offers(Capability::ProjectMembers)
            && self.can_manage_project(id)
            && self.is_project_open(id)
    }

    /// False if nothing changed. Whoever closes a project to others stays in it,
    /// and so does anyone who left the workspace, for when they come back.
    pub fn set_project_members(
        &mut self,
        id: ProjectId,
        is_restricted: bool,
        people: &[MemberId],
    ) -> bool {
        let Some(project) = self
            .project(id)
            .filter(|_| self.can_set_project_members(id))
        else {
            return false;
        };
        let stays = |it: &MemberId| {
            people.contains(it)
                || !self.is_active(*it)
                || is_restricted && *it == self.me && !self.may(Permission::ManageMembers)
        };
        let known = project.members.iter().copied();
        let mut members: Vec<_> = known.filter(stays).collect();
        for person in [self.me].iter().filter(|it| stays(it)).chain(people) {
            if self.is_active(*person) && !members.contains(person) {
                members.push(*person);
            }
        }
        let mut projects = self.projects.iter_mut();
        let Some(project) = projects
            .find(|it| it.id == id && (it.is_restricted != is_restricted || it.members != members))
        else {
            return false;
        };
        (project.is_restricted, project.members) = (is_restricted, members);
        true
    }

    /// Whoever holds open tasks of a project or helps with them.
    pub fn people_at_work(&self, id: ProjectId) -> Vec<MemberId> {
        let tasks = self.tasks().filter(|task| task.project == id);
        let open = tasks.filter(|task| task.status != TaskStatus::Done);
        let people = open.flat_map(|task| [task.owner].into_iter().chain(task.helpers()));
        let people: BTreeSet<_> = people.filter(|it| self.is_active(*it)).collect();
        people.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Access, CommentId, DocHome, TaskDraft, TaskId, mock};

    const PORTAL: ProjectId = ProjectId(1);
    const PERSONAL: ProjectId = ProjectId(4);
    const TASK: TaskId = TaskId(214);
    const RANI: MemberId = MemberId(2);
    const AGUS: MemberId = MemberId(6);

    fn become_one(data: &mut Workspace, access: Access) {
        let me = data.me();
        data.member_mut(me).expect("it is me").access = access;
    }

    #[test]
    fn only_members_and_managers_see_a_restricted_project() {
        let mut data = mock::workspace();
        become_one(&mut data, Access::Member);
        let me = data.me();
        assert!(data.sees_project(AGUS, PORTAL));
        assert!(data.set_project_members(PORTAL, true, &[RANI]));
        // Whoever closes it stays in it.
        let project = data.project(PORTAL).expect("still in sight");
        assert!(project.members.contains(&me) && project.members.contains(&RANI));
        assert!(data.sees_project(RANI, PORTAL) && !data.sees_project(AGUS, PORTAL));
        let manager = data.members().iter().find(|it| it.access == Access::Admin);
        assert!(data.sees_project(manager.expect("there is one").id, PORTAL));
        // Nobody gets work that they cannot open.
        assert!(!data.can_work_on(TASK, AGUS));
        assert!(!data.set_task_owner(TASK, AGUS));
        let made = data.create_task(&TaskDraft {
            title: "Zirkonium".into(),
            ..TaskDraft::blank(PORTAL, AGUS)
        });
        assert_eq!(data.task(made.expect("made")).map(|it| it.owner), Some(me));

        data.me = AGUS;
        assert!(data.project(PORTAL).is_none() && data.task(TASK).is_none());
        assert!(!data.set_project_members(PORTAL, false, &[AGUS]));
        data.me = me;
        assert!(data.set_project_members(PORTAL, false, &[]));
        assert!(!data.set_project_members(PORTAL, false, &[]));
        assert!(data.sees_project(AGUS, PORTAL));
        assert!(!data.set_project_members(PERSONAL, true, &[]));
    }

    #[test]
    fn a_guest_reads_and_comments() {
        let mut data = mock::workspace();
        let me = data.me();
        let home = DocHome::Project(PORTAL);
        let doc = data.create_doc(home, "Denah", "").expect("made");
        assert!(data.set_project_members(PORTAL, false, &[me]));
        become_one(&mut data, Access::Guest);
        assert!(data.is_project_open(PORTAL) && !data.can_work_in(PORTAL));
        let draft = TaskDraft {
            title: "Zirkonium".into(),
            ..TaskDraft::blank(PORTAL, me)
        };
        assert!(data.create_task(&draft).is_none());
        assert!(!data.rename_task(TASK, "Zirkonium"));
        assert!(!data.add_step(TASK, "Zirkonium"));
        assert!(data.delete_task(TASK).is_none());
        assert!(!data.can_write_docs(home) && !data.delete_doc(doc));

        let answers = None::<CommentId>;
        assert!(data.answer_comment(TASK, answers, "sudah"));
        assert!(data.can_comment_docs(home));
        assert!(data.comment_doc(doc, None, "sudah").is_some());
        // What is theirs alone stays as it was.
        let own = data.create_task(&TaskDraft {
            project: PERSONAL,
            ..draft
        });
        let own = own.expect("made");
        assert!(data.rename_task(own, "Helium"));
        assert!(data.move_to_project(own, PORTAL).is_none());
    }
}
