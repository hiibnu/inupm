//! What must hold about roles, people who left, and several workspaces.

use inupm_domain::{
    Access, ConversationId, Deed, InboxSource, MemberId, ProjectId, Repeat, RuleHome, RulePlan,
    TalkPlace, TaskDraft, TaskId, TaskStatus, Trigger, Workspace, mock,
};

const LAUNCH: ConversationId = ConversationId(1);
const WITH_RANI: ConversationId = ConversationId(102);
const RANI: MemberId = MemberId(2);
const PORTAL: ProjectId = ProjectId(1);
const TASK: TaskId = TaskId(214);

fn become_guest(data: &mut Workspace) {
    let me = data.me();
    data.set_access(me, Access::Guest).expect("another owner");
}

/// A project that a guest in the same channels does not see.
fn closed_to_guests() -> ProjectId {
    let mut data = mock::workspace();
    let all: Vec<_> = data.projects().into_iter().map(|it| it.id).collect();
    become_guest(&mut data);
    let hidden = all.into_iter().find(|id| data.project(*id).is_none());
    hidden.expect("a project without a channel")
}

#[test]
fn nobody_answers_after_they_left() {
    let mut data = mock::workspace();
    data.set_task_owner(TASK, RANI);
    data.take_cue();
    assert!(data.comment(TASK, "Sudah sampai mana?"));
    let cue = data.take_cue().expect("something to answer");
    assert_eq!(data.who_answers(cue), Some(RANI));
    data.deactivate(RANI).expect("an ordinary member");
    assert_ne!(data.who_answers(cue), Some(RANI));
}

#[test]
fn a_guest_no_longer_reads_news_from_a_closed_project() {
    let project = closed_to_guests();
    let mut data = mock::workspace();
    let me = data.me();
    let review = data.stage_for(project, TaskStatus::InReview);
    let plan = RulePlan {
        name: "Kabari".into(),
        home: RuleHome::Project(project),
        trigger: Trigger::Status(review),
        conditions: Vec::new(),
        deeds: vec![
            Deed::Assign(me),
            Deed::Tell {
                who: me,
                text: "{tugas}".into(),
            },
        ],
    };
    let (rule, _) = data.make_rule(&plan).expect("complete");
    let task = data
        .create_task(&TaskDraft {
            title: "Gaji direksi".into(),
            ..TaskDraft::blank(project, RANI)
        })
        .expect("a title");
    data.set_task_status(task, TaskStatus::InReview);
    data.run_rules();
    let about = |data: &Workspace| {
        let is_about = |source: InboxSource| {
            source == InboxSource::Task(task)
                || matches!(source, InboxSource::Run(id, _) if id == rule)
        };
        data.inbox().filter(|item| is_about(item.source)).count()
    };
    assert_eq!(about(&data), 2);
    become_guest(&mut data);
    assert!(data.task(task).is_none());
    assert_eq!(about(&data), 0);
}

#[test]
fn nobody_goes_on_typing_in_a_workspace_that_is_not_open() {
    let mut data = mock::workspace();
    data.post(WITH_RANI, "Terima kasih ya");
    let cue = data.take_cue().expect("something to answer");
    assert!(data.start_typing(cue));
    let place = TalkPlace::Chat(WITH_RANI);
    assert!(data.typing_in(place).is_some());
    let home = data.id();
    let other = data.workspaces().into_iter().find(|it| !it.is_open);
    assert!(data.switch_workspace(other.expect("another one").id));
    assert!(data.switch_workspace(home));
    assert_eq!(data.typing_in(place), None);
}

#[test]
fn undoing_a_removal_brings_nobody_back_who_left_for_good() {
    let mut data = mock::workspace();
    let removal = data.remove_person(LAUNCH, RANI).expect("she was there");
    data.deactivate(RANI).expect("an ordinary member");
    data.undo_chat_change(&removal);
    let chat = data.conversation(LAUNCH).expect("it exists");
    assert!(!chat.members.contains(&RANI));
}

#[test]
fn work_that_begins_after_someone_left_is_not_theirs() {
    let mut data = mock::workspace();
    let nadia = MemberId(11);
    data.set_task_owner(TASK, RANI);
    data.set_helpers(TASK, &[nadia]);
    let step = data.task(TASK).expect("it exists").steps[0].id;
    data.set_step_owner(TASK, step, Some(nadia));
    data.set_task_repeat(TASK, Some(Repeat::Weekly));
    data.deactivate(RANI).expect("an ordinary member");
    data.deactivate(nadia).expect("an ordinary member");
    data.set_task_status(TASK, TaskStatus::Done);
    let next = data.next_of(TASK).expect("made");
    assert_eq!(next.owner, data.me());
    assert_eq!(next.helpers().count(), 0);
    assert!(next.steps.iter().all(|step| step.owner != Some(nadia)));
    let draft = TaskDraft {
        title: "Baru".into(),
        ..TaskDraft::blank(PORTAL, RANI)
    };
    let task = data.create_task(&draft).expect("a title");
    assert_eq!(data.task(task).map(|it| it.owner), Some(data.me()));
}

#[test]
fn a_group_that_i_left_is_not_the_one_i_start() {
    let mut data = mock::workspace();
    let (dewi, agus) = (MemberId(3), MemberId(6));
    let old = data.start_chat(&[RANI, dewi, agus]).expect("a group");
    data.leave_chat(old).expect("a group of four");
    let new = data.start_chat(&[RANI, dewi]).expect("a group");
    assert_ne!(new, old);
    assert!(data.is_visible(new));
}
