//! What people do with projects, tags, and tasks.

use inupm_protocol::{
    Answer, Command, Comment, CommentId, ConversationId, Dates, Day, Due, FieldId, FieldKind,
    FieldValue, FileId, FilePurpose, Happened, LabelField, LinkIs, Load, MemberId, MessageId,
    NewComment, NewDetails, NewField, NewMessage, NewOption, NewProject, NewStage, NewStep,
    NewTask, NewTemplate, OptionId, Outcome, Page, Priority, Project, ProjectField, ProjectId,
    Record, RecordKey, RefusalReason, RelationKind, Repeat, StageId, StageKind, StepField, StepId,
    Tag, TagId, Task, TaskField, TaskId, TaskPlan, TemplateId,
};

use super::{
    Copy, Person, World, batch, content, files::some_bytes, fresh, message_id, new_task, sets,
};

pub const TAKEN: RefusalReason = RefusalReason::Taken;
pub const FULL: RefusalReason = RefusalReason::Full;
pub const UNSUPPORTED: RefusalReason = RefusalReason::Unsupported;

/// Both wait for the same lock, so that neither knows of the other. The first
/// one waits longer, so it mostly runs first.
pub async fn at_once(
    world: &World,
    first: (&Person, Command),
    second: (&Person, Command),
) -> [Answer; 2] {
    let held = world.hold().await;
    let mut waiting = Vec::new();
    for (person, command) in [first, second] {
        let person = person.clone();
        let sent = batch(vec![command]);
        waiting.push(tokio::spawn(async move { person.send(&sent).await }));
        let count = i64::try_from(waiting.len()).unwrap();
        world.wait_for_blocked(count).await;
    }
    held.commit().await.unwrap();
    let [first, second] = waiting.try_into().ok().unwrap();
    [first.await.unwrap(), second.await.unwrap()]
}

pub fn accepted(answers: &[Answer]) -> usize {
    let accepted = answers.iter();
    accepted
        .filter(|it| it.outcome == Outcome::Accepted)
        .count()
}

/// Small, so that its stages have room, and never one that the server gives.
pub fn project_id() -> ProjectId {
    ProjectId::new(1_000_000 + fresh()).unwrap()
}

pub fn stage_id() -> StageId {
    content().into()
}

pub fn field_id() -> FieldId {
    content().into()
}

pub fn option_id() -> OptionId {
    content().into()
}

pub fn tag_id() -> TagId {
    content().into()
}

pub fn step_id() -> StepId {
    content().into()
}

pub fn new_project(name: &str, prefix: &str) -> NewProject {
    NewProject {
        id: project_id(),
        name: name.to_owned(),
        prefix: prefix.to_owned(),
    }
}

pub fn renames_project(project: ProjectId, name: &str) -> Command {
    Command::ChangeProject {
        project,
        to: ProjectField::Name {
            value: name.to_owned(),
        },
        only_if: None,
    }
}

pub fn archives(project: ProjectId, is_archived: bool) -> Command {
    Command::ChangeProject {
        project,
        to: ProjectField::Archived { is_archived },
        only_if: None,
    }
}

pub fn new_stage(project: ProjectId, kind: StageKind, name: &str) -> NewStage {
    NewStage {
        id: stage_id(),
        project,
        kind,
        name: name.to_owned(),
        color: None,
        after: None,
    }
}

pub fn new_field(project: ProjectId, kind: FieldKind, name: &str, options: &[&str]) -> NewField {
    let options = options.iter().map(|name| NewOption {
        id: option_id(),
        name: (*name).to_owned(),
        color: 1,
    });
    NewField {
        id: field_id(),
        project,
        name: name.to_owned(),
        kind,
        is_shown: false,
        options: options.collect(),
    }
}

pub fn creates_tag(id: TagId, name: &str, private_in: Option<ProjectId>) -> Command {
    Command::CreateTag {
        id,
        name: name.to_owned(),
        color: 7,
        private_in,
    }
}

pub fn renames_tag(tag: TagId, name: &str) -> Command {
    Command::ChangeTag {
        tag,
        to: LabelField::Name {
            value: name.to_owned(),
        },
        only_if: None,
    }
}

pub fn tags(task: TaskId, tag: TagId, is_on: bool) -> Command {
    Command::TagTask {
        task,
        tag,
        is_on,
        before: None,
    }
}

pub fn helps(task: TaskId, member: MemberId, is_helping: bool) -> Command {
    Command::SetHelper {
        task,
        member,
        is_helping,
    }
}

pub fn new_step(text: &str) -> NewStep {
    NewStep {
        id: step_id(),
        text: text.to_owned(),
        owner: None,
        due: None,
    }
}

pub fn adds_step(task: TaskId, step: NewStep, after: Option<StepId>) -> Command {
    Command::AddStep { task, step, after }
}

pub fn sets_step(step: StepId, to: StepField) -> Command {
    Command::ChangeStep {
        step,
        to,
        only_if: None,
    }
}

pub fn joins(task: TaskId, whole: Option<TaskId>) -> Command {
    sets(task, TaskField::Whole { value: whole })
}

pub fn fills(task: TaskId, field: FieldId, value: Option<FieldValue>) -> Command {
    sets(task, TaskField::Value { field, value })
}

pub fn to_stage(task: TaskId, stage: StageId) -> Command {
    sets(task, TaskField::Stage { value: stage })
}

pub fn relates(task: TaskId, other: TaskId, kind: Option<RelationKind>) -> Command {
    Command::Relate {
        task,
        other,
        kind,
        only_if: None,
    }
}

pub fn moves(task: TaskId, from: ProjectId, to: ProjectId) -> Command {
    Command::MoveTask { task, to, from }
}

pub fn with(project: ProjectId, title: &str, owner: MemberId, details: NewDetails) -> NewTask {
    NewTask {
        details,
        ..new_task(project, title, owner)
    }
}

pub fn comment_id() -> CommentId {
    content().into()
}

pub fn template_id() -> TemplateId {
    content().into()
}

pub fn new_comment(task: TaskId, body: &str, files: &[FileId]) -> NewComment {
    NewComment {
        id: comment_id(),
        task,
        body: body.to_owned(),
        answers: None,
        files: files.to_vec(),
    }
}

pub fn likes(comment: CommentId, is_on: bool) -> Command {
    Command::ReactToComment {
        comment,
        emoji: inupm_protocol::Emoji::Plain {
            text: "🎉".to_owned(),
        },
        is_on,
    }
}

pub fn edits(comment: CommentId, body: &str) -> Command {
    Command::EditComment {
        comment,
        body: body.to_owned(),
    }
}

pub fn repeats(task: TaskId, value: Option<Repeat>) -> Command {
    sets(task, TaskField::Repeat { value })
}

pub fn is_due(task: TaskId, start: Option<i32>, due: Option<i32>) -> Command {
    let due = due.map(|day| Due {
        day: Day::try_from(day).unwrap(),
        minute: None,
    });
    let start = start.map(|day| Day::try_from(day).unwrap());
    sets(
        task,
        TaskField::Dates {
            value: Dates { start, due },
        },
    )
}

pub fn links(message: MessageId, task: Option<TaskId>) -> Command {
    Command::LinkMessage {
        message,
        task,
        only_if: None,
    }
}

pub fn links_if(message: MessageId, task: Option<TaskId>, now: Option<TaskId>) -> Command {
    Command::LinkMessage {
        message,
        task,
        only_if: Some(LinkIs { task: now }),
    }
}

pub fn shares(conversation: ConversationId, task: TaskId) -> NewMessage {
    NewMessage {
        shares: Some(task),
        ..NewMessage::text(message_id(), conversation, "")
    }
}

pub fn plan_of(title: &str, owner: MemberId) -> TaskPlan {
    TaskPlan {
        title: title.to_owned(),
        description: String::new(),
        priority: Priority::Normal,
        owner,
        helpers: Vec::new(),
        start: None,
        due: None,
        tags: Vec::new(),
        values: Vec::new(),
        steps: Vec::new(),
        repeat: None,
        whole: None,
    }
}

pub fn new_template(project: ProjectId, name: &str, plans: Vec<TaskPlan>) -> NewTemplate {
    NewTemplate {
        id: template_id(),
        project,
        name: name.to_owned(),
        plans,
    }
}

impl Person {
    pub async fn comment(&self, task: TaskId, body: &str) -> CommentId {
        let new = new_comment(task, body, &[]);
        let id = new.id;
        self.act(Command::AddComment(new)).await;
        id
    }

    pub async fn task_file(&self, name: &str) -> FileId {
        self.upload(name, FilePurpose::Task, &some_bytes(40)).await
    }

    /// What the server answers to a load right now.
    pub async fn look_up(&self, load: Load) -> Page {
        let mut copy = self.copy().await;
        let mut live = self.follow(&copy).await;
        copy.load(&mut live, load).await
    }

    pub async fn comments(&self, task: TaskId) -> Vec<Comment> {
        let load = Load::Comments { task, before: None };
        let records = self.look_up(load).await.records.into_iter();
        let comments = records.map(|it| match it {
            Record::Comment(it) => it,
            other => panic!("{other:?}"),
        });
        comments.collect()
    }

    /// The task that came after this one.
    pub async fn next_of(&self, task: TaskId) -> Option<TaskId> {
        self.see(task).await.details.next
    }

    pub async fn finish(&self, task: TaskId) {
        let project = self.see(task).await.project;
        let stages = self.sees_project(project).await.stages;
        let done = stages.iter().find(|it| it.kind == StageKind::Done);
        self.act(to_stage(task, done.unwrap().id)).await;
    }

    pub async fn reopen(&self, task: TaskId) {
        let project = self.see(task).await.project;
        let stages = self.sees_project(project).await.stages;
        let open = stages.iter().find(|it| it.kind == StageKind::NotStarted);
        self.act(to_stage(task, open.unwrap().id)).await;
    }

    pub async fn do_all(&self, commands: Vec<Command>) {
        for command in commands {
            self.act(command).await;
        }
    }

    pub async fn refused(&self, command: Command, reason: RefusalReason) {
        let outcome = self.try_to(command.clone()).await;
        assert_eq!(outcome, super::refused(reason), "{command:?}");
    }

    /// The tag that a new one with this name turned out to be.
    pub async fn make_tag(&self, name: &str, private_in: Option<ProjectId>) -> TagId {
        let id = tag_id();
        let sent = batch(vec![creates_tag(id, name, private_in)]);
        let answer = self.send(&sent).await;
        assert_eq!(answer.outcome, Outcome::Accepted);
        let known = answer.replaced_tags.iter().find(|it| it.from == id);
        known.map_or(id, |it| it.to)
    }

    pub async fn make_project(&self, name: &str, prefix: &str) -> ProjectId {
        let new = new_project(name, prefix);
        let id = new.id;
        self.act(Command::CreateProject(new)).await;
        id
    }

    pub async fn part(&self, project: ProjectId, whole: TaskId, title: &str) -> TaskId {
        let details = NewDetails {
            whole: Some(whole),
            ..NewDetails::default()
        };
        let new = with(project, title, self.id, details);
        let id = new.id;
        self.act(Command::CreateTask(new)).await;
        id
    }

    pub async fn step(&self, task: TaskId, text: &str) -> StepId {
        let step = new_step(text);
        let id = step.id;
        self.act(adds_step(task, step, None)).await;
        id
    }

    pub async fn see(&self, task: TaskId) -> Task {
        let copy = self.copy().await;
        copy.task(task).expect("they see it").clone()
    }

    pub async fn sees_task(&self, task: TaskId) -> bool {
        self.copy().await.task(task).is_some()
    }

    pub async fn sees_tag(&self, tag: TagId) -> Option<Tag> {
        self.copy().await.tag(tag).cloned()
    }

    pub async fn sees_project(&self, id: ProjectId) -> Project {
        let copy = self.copy().await;
        let project = copy.projects().find(|it| it.id == id);
        project.expect("they see it").clone()
    }
}

impl Copy {
    pub fn tag(&self, id: TagId) -> Option<&Tag> {
        match self.records.get(&RecordKey::Tag { id })? {
            Record::Tag(it) => Some(it),
            _ => None,
        }
    }

    pub fn tags(&self) -> impl Iterator<Item = &Tag> {
        self.records.values().filter_map(|it| match it {
            Record::Tag(it) => Some(it),
            _ => None,
        })
    }
}

impl World {
    /// Everything that was written down about a task, by the numbers of the
    /// entries.
    pub async fn history(&self, task: TaskId) -> Vec<Happened> {
        let query = "SELECT what FROM task_changes WHERE task_id = $1 ORDER BY number";
        let query = sqlx::query_scalar::<_, serde_json::Value>(query).bind(i64::from(task));
        let rows = query.fetch_all(&self.pool).await.unwrap();
        let entries = rows.into_iter().map(serde_json::from_value);
        entries.collect::<Result<_, _>>().unwrap()
    }

    /// As if everything up to now had happened a while ago.
    pub async fn let_time_pass(&self) {
        self.run("UPDATE task_changes SET changed_at = changed_at - interval '6 minutes'")
            .await;
    }

    pub async fn make_guest(&self, person: &Person) {
        let update = "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2";
        self.sql(update, person.id).await;
    }

    /// Lets everyone in the channel see the project.
    pub async fn link(&self, channel: inupm_protocol::ConversationId, project: ProjectId) {
        let update = "UPDATE conversations SET project_id = $1 WHERE id = $2";
        let query = sqlx::query(update).bind(i64::from(project));
        let done = query.bind(i64::from(channel)).execute(&self.pool).await;
        assert_eq!(done.unwrap().rows_affected(), 1);
    }
}
