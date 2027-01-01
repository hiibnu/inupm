//! Sections 36 and 39 to 43: what is said about tasks, their files, tasks that
//! come back, templates, links with messages, and pages.

mod repeats;

use inupm_protocol::{
    Comment, CommentId, CommentStretch, File, FileId, Handoff, Happened, KeyIn, LinkIs, Load,
    NewComment, NewDetails, NewTemplate, Origin, Page, Reaction, Repeat, TaskChange, TaskDetails,
    TaskFile, TaskLink, TaskName, Template, TemplateId, Timestamp, emoji::Emoji,
};

use super::{
    work::{TAKEN, goes, is_same_name},
    *,
};

const FULL: RefusalReason = RefusalReason::Full;

#[derive(Clone, Debug)]
struct FileRow {
    task: TaskId,
    it: TaskFile,
    is_removed: bool,
}

#[derive(Clone, Debug)]
struct Follow {
    finished: TaskId,
    next: TaskId,
    /// The next one and its parts, as they were made.
    made: Vec<(Task, TaskDetails)>,
    repeat: Repeat,
    is_over: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Said {
    pub is_on: bool,
    comments: BTreeMap<CommentId, Kept<Comment>>,
    last_comments: BTreeMap<TaskId, u64>,
    /// What came for a task, and who sent it.
    uploads: BTreeMap<FileId, (File, MemberId)>,
    used: BTreeSet<FileId>,
    files: Vec<FileRow>,
    removed: BTreeSet<(CommentId, FileId)>,
    templates: BTreeMap<TemplateId, Kept<Template>>,
    repeats: BTreeMap<TaskId, Repeat>,
    follows: Vec<Follow>,
    finished: BTreeMap<TaskId, Timestamp>,
    handoffs: BTreeMap<TaskId, Handoff>,
    changes: Vec<TaskChange>,
}

impl Server {
    /// One that knows everything of step 4.
    pub fn with_talk() -> Self {
        let mut server = Self::with_work();
        server.capabilities.extend([
            Capability::Files,
            Capability::Comments,
            Capability::TaskFiles,
            Capability::Repeating,
            Capability::Templates,
            Capability::TaskHistory,
            Capability::TaskLinks,
        ]);
        server.data.said.is_on = true;
        server
    }

    pub fn has_upload(&mut self, by: u64, file: File) {
        self.data.said.uploads.insert(file.id, (file, member(by)));
    }

    /// The answer to a question, as of now.
    pub fn page(&self, me: u64, request: u32, load: &Load) -> Page {
        let me = member(me);
        let data = &self.data;
        let mut page = Page {
            request,
            at: self.seq(),
            ..Page::default()
        };
        match load {
            Load::Comments { task, before } if data.sees_task(me, *task) => {
                let all = data.living_comments(*task);
                let older = |it: &&&Comment| before.is_none_or(|before| it.position < before);
                let there: Vec<_> = all.iter().filter(older).collect();
                let left = there.len().saturating_sub(limits::PAGE);
                let from = match there.get(left) {
                    Some(first) if left > 0 => first.position,
                    _ => Position(1),
                };
                page.comments = Some(CommentStretch { task: *task, from });
                let keys = there[left..].iter();
                let keys = keys.map(|it| RecordKey::Comment { id: it.id });
                page.records = keys.filter_map(|key| data.load(me, key)).collect();
            }
            Load::CommentPieces { comments } if comments.len() <= limits::PIECES => {
                let keys = comments.iter().map(|id| RecordKey::Comment { id: *id });
                let records = keys.filter_map(|key| data.load(me, key));
                let is_seen = |it: &Record| data.sees(me, it.scope());
                page.records = records.filter(is_seen).collect();
            }
            Load::History { task, before } if data.sees_task(me, *task) => {
                let all = data.changes_for(me, |it| it.task == *task);
                page.count = before.is_none().then(|| small(all.len()));
                let older = |it: &TaskChange| before.is_none_or(|before| it.number < before);
                let there = all.into_iter().rev().filter(older);
                page.changes = there.take(limits::HISTORY_PAGE).collect();
            }
            Load::LatestChanges { project } if data.sees(me, Scope::Project { id: *project }) => {
                let is_in = |it: &TaskChange| {
                    let task = &data.tasks[&it.task];
                    !task.is_deleted && task.it.project == *project
                };
                let all = data.changes_for(me, is_in);
                page.changes = all.into_iter().rev().take(6).collect();
            }
            Load::Talk { task, before } if data.sees_task(me, *task) => {
                let mut all: Vec<_> = data.messages_with(me, *task).collect();
                all.sort_by_key(|it| (it.at, it.id));
                all.reverse();
                page.count = before.is_none().then(|| small(all.len()));
                let first = before.and_then(|id| all.iter().position(|it| it.id == id));
                let first = first.map_or(0, |ix| ix + 1);
                let there = all[first..].iter().take(limits::TALK_PAGE);
                page.messages = there.map(|it| it.id).collect();
                let keys = page
                    .messages
                    .iter()
                    .map(|id| RecordKey::Message { id: *id });
                page.records = keys.filter_map(|key| data.load(me, key)).collect();
            }
            Load::TasksIn { conversation } => {
                let scope = Scope::Conversation { id: *conversation };
                let tasks = data.tasks.keys().filter(|id| {
                    let mut about = data.messages_with(me, **id);
                    data.sees(me, scope)
                        && data.sees_task(me, **id)
                        && about.any(|it| it.conversation == *conversation)
                });
                page.tasks = tasks.copied().collect();
            }
            Load::RuleRuns { rule } => page.runs = data.runs_for(me, *rule),
            Load::DocVersions { .. } => self.versions_page(me, load, &mut page),
            other if data.post.is_on => self.inbox_page(me, other, &mut page),
            _ => {}
        }
        page
    }
}

fn small(count: usize) -> u32 {
    u32::try_from(count).expect("few")
}

impl Said {
    /// As if a rule had done the last thing in the history of a task.
    pub fn credit(&mut self, task: TaskId, by: Option<wire::ByRule>) {
        let last = self.changes.iter_mut().rfind(|it| it.task == task);
        last.expect("something happened").rule = by;
    }
}

impl Data {
    fn sees_task(&self, me: MemberId, id: TaskId) -> bool {
        self.tasks.get(&id).is_some_and(|it| {
            let id = it.it.project;
            !it.is_deleted && self.sees(me, Scope::Project { id })
        })
    }

    fn messages_with(&self, me: MemberId, task: TaskId) -> impl Iterator<Item = &Message> {
        let living = self.messages.values().filter(|it| !it.is_deleted);
        let about = living
            .map(|it| &it.it)
            .filter(move |it| it.task.as_ref().is_some_and(|it| it.task == task));
        about.filter(move |it| {
            let id = it.conversation;
            self.sees(me, Scope::Conversation { id })
        })
    }

    pub(super) fn has_comment(&self, id: CommentId) -> bool {
        self.said.comments.contains_key(&id)
    }

    pub(super) fn comment_row(&self, id: CommentId) -> &Kept<Comment> {
        &self.said.comments[&id]
    }

    pub(super) fn commenters(&self, task: TaskId) -> Vec<MemberId> {
        let all = self.living_comments(task);
        all.iter().map(|it| it.author).collect()
    }

    fn living_comments(&self, task: TaskId) -> Vec<&Comment> {
        let all = self.said.comments.values().filter(|it| !it.is_deleted);
        let own = all.map(|it| &it.it).filter(|it| it.task == task);
        let mut own: Vec<_> = own.collect();
        own.sort_by_key(|it| it.position);
        own
    }

    fn changes_for(&self, me: MemberId, is_it: impl Fn(&TaskChange) -> bool) -> Vec<TaskChange> {
        let sees = |id: ProjectId| self.sees(me, Scope::Project { id });
        let all = self.said.changes.iter().filter(|it| is_it(it));
        let all = all.map(|it| {
            let mut change = it.clone();
            if let Happened::Copied { of: key } | Happened::Repeated { after: key } =
                &mut change.what
            {
                key.take_if(|it| !sees(it.project));
            }
            change
        });
        all.collect()
    }

    pub(super) fn comment_record(&self, id: CommentId) -> Option<Comment> {
        let kept = self.said.comments.get(&id).filter(|it| !it.is_deleted)?;
        let task = self.tasks.get(&kept.it.task).filter(|it| !it.is_deleted)?;
        let mut comment = kept.it.clone();
        comment.project = task.it.project;
        let is_removed = |it: &File| self.said.removed.contains(&(id, it.id));
        comment.files.retain(|it| !is_removed(it));
        Some(comment)
    }

    pub(super) fn template_record(&self, id: TemplateId) -> Option<Template> {
        let kept = self.said.templates.get(&id).filter(|it| !it.is_deleted)?;
        Some(kept.it.clone())
    }

    pub(super) fn template_keys(&self, project: ProjectId) -> impl Iterator<Item = RecordKey> {
        let own = self.said.templates.values();
        let own = own.filter(move |it| it.it.project == project);
        own.map(|it| RecordKey::Template { id: it.it.id })
    }

    /// What a reader does not see is not in a message.
    pub(super) fn message_for(&self, me: MemberId, mut message: Message) -> Message {
        if let Some(link) = &mut message.task {
            link.project = self.tasks[&link.task].it.project;
        }
        let sees = |id: ProjectId| self.sees(me, Scope::Project { id });
        message.task.take_if(|it| !sees(it.project));
        message.doc.take_if(|it| !self.sees(me, it.home.scope()));
        if let Some(quote) = &mut message.quote {
            if let Some(rule) = &mut quote.rule {
                *rule = self.by_rule(rule.id);
            }
            quote.source.take_if(|it| {
                !self.sees(
                    me,
                    Scope::Conversation {
                        id: it.conversation,
                    },
                )
            });
        }
        message
    }

    /// Adds what is in this file to the details of a task.
    pub(super) fn say_more(&self, task: &Task, details: &mut TaskDetails) {
        let said = &self.said;
        if !said.is_on {
            return;
        }
        let own = said
            .files
            .iter()
            .filter(|it| it.task == task.id && !it.is_removed);
        details.files = own.map(|it| it.it.clone()).collect();
        details.repeat = said.repeats.get(&task.id).copied();
        let mut follows = said.follows.iter();
        let follow = follows.find(|it| it.finished == task.id && !it.is_over);
        details.next = follow.map(|it| it.next).filter(|next| {
            let next = &self.tasks[next];
            !next.is_deleted && next.it.project == task.project
        });
        details.comments = small(self.living_comments(task.id).len());
        details.finished_at = said.finished.get(&task.id).copied();
        details.handoff = said.handoffs.get(&task.id).copied();
    }

    // Comments

    fn note_comment(&mut self, id: CommentId, is_new: bool, is_gone: bool) {
        let task = self.said.comments[&id].it.task;
        let project = self.tasks[&task].it.project;
        let scope = Some(Scope::Project { id: project });
        let (before, after) = (scope.filter(|_| !is_new), scope.filter(|_| !is_gone));
        self.note(RecordKey::Comment { id }, before, after);
        if is_new || is_gone {
            self.touch(task);
        }
    }

    fn add_comment(&mut self, by: MemberId, new: &NewComment) -> Outcomes {
        self.living_task(by, new.task)?;
        let body = limits::clean_text(&new.body);
        if body.is_empty() && new.files.is_empty()
            || !limits::fits(body, limits::COMMENT)
            || new.files.len() > limits::FILES
        {
            return Err(Invalid);
        }
        let is_free = !self.said.comments.contains_key(&new.id);
        let living = self.living_comments(new.task);
        let is_there = |id| living.iter().any(|it| it.id == id);
        if !is_free || !new.answers.is_none_or(is_there) {
            return Err(Unavailable);
        }
        let files = self.take_uploads(by, &new.files)?;
        let last = self.said.last_comments.entry(new.task).or_insert(0);
        *last += 1;
        let it = Comment {
            id: new.id,
            task: new.task,
            project: self.tasks[&new.task].it.project,
            position: Position(*last),
            author: by,
            at: real_time(),
            body: body.to_owned(),
            is_edited: false,
            answers: new.answers,
            files,
            reactions: Vec::new(),
        };
        let is_deleted = false;
        self.said.comments.insert(new.id, Kept { it, is_deleted });
        self.note_comment(new.id, true, false);
        Ok(())
    }

    fn comment(&mut self, by: MemberId, id: CommentId) -> Outcomes<&mut Kept<Comment>> {
        let task = self.said.comments.get(&id).ok_or(Unavailable)?.it.task;
        self.living_task(by, task)?;
        self.said.comments.get_mut(&id).ok_or(Unavailable)
    }

    fn own_comment(&mut self, by: MemberId, id: CommentId) -> Outcomes<&mut Kept<Comment>> {
        let kept = self.comment(by, id)?;
        (kept.it.author == by).then_some(kept).ok_or(Unavailable)
    }

    fn edit_comment(&mut self, by: MemberId, id: CommentId, body: &str) -> Outcomes {
        let body = limits::clean_text(body);
        let kept = self.own_comment(by, id)?;
        if kept.is_deleted {
            return Err(Unavailable);
        }
        if !limits::fits(body, limits::COMMENT) || body.is_empty() && kept.it.files.is_empty() {
            return Err(Invalid);
        }
        if kept.it.body != body {
            kept.it.body = body.to_owned();
            kept.it.is_edited = true;
            self.note_comment(id, false, false);
        }
        Ok(())
    }

    fn set_comment(&mut self, by: MemberId, id: CommentId, is_deleted: bool) -> Outcomes {
        let kept = self.own_comment(by, id)?;
        if kept.is_deleted != is_deleted {
            kept.is_deleted = is_deleted;
            self.note_comment(id, !is_deleted, is_deleted);
        }
        Ok(())
    }

    fn react_to_comment(
        &mut self,
        by: MemberId,
        id: CommentId,
        emoji: &Emoji,
        is_on: bool,
    ) -> Outcomes {
        let kept = self.comment(by, id)?;
        if kept.is_deleted {
            return Err(Unavailable);
        }
        let reactions = &mut kept.it.reactions;
        let known = reactions.iter_mut().find(|it| it.emoji == *emoji);
        let is_there = known.as_ref().is_some_and(|it| it.by.contains(&by));
        if is_there == is_on {
            return Ok(());
        }
        match known {
            Some(known) if is_on => known.by.push(by),
            Some(known) => known.by.retain(|it| *it != by),
            None => reactions.push(Reaction {
                emoji: emoji.clone(),
                by: vec![by],
            }),
        }
        reactions.retain(|it| !it.by.is_empty());
        let task = kept.it.task;
        self.note_comment(id, false, false);
        self.touch(task);
        if self.post.is_on {
            self.tell_reaction(by, inbox::About::Comment(id), is_on);
        }
        Ok(())
    }

    // Files

    pub(super) fn take_uploads(&mut self, by: MemberId, ids: &[FileId]) -> Outcomes<Vec<File>> {
        let mut files = Vec::new();
        for id in ids {
            let known = self.said.uploads.get(id).filter(|it| it.1 == by);
            let file = known.ok_or(Unavailable)?.0.clone();
            if !self.said.used.insert(*id) {
                return Err(Unavailable);
            }
            files.push(file);
        }
        Ok(files)
    }

    fn count_files(&self, task: TaskId) -> usize {
        let files = self.said.files.iter();
        files.filter(|it| it.task == task && !it.is_removed).count()
    }

    fn put_files(&mut self, by: MemberId, task: TaskId, files: Vec<File>) {
        let rows = files.into_iter().map(|file| FileRow {
            task,
            it: TaskFile {
                file,
                by,
                at: real_time(),
            },
            is_removed: false,
        });
        self.said.files.extend(rows);
    }

    fn add_files(&mut self, by: MemberId, task: TaskId, ids: &[FileId]) -> Outcomes {
        self.living_task(by, task)?;
        if ids.is_empty() {
            return Err(Invalid);
        }
        if self.count_files(task) + ids.len() > limits::TASK_FILES {
            return Err(FULL);
        }
        let files = self.take_uploads(by, ids)?;
        self.put_files(by, task, files);
        self.touch(task);
        Ok(())
    }

    fn set_file(&mut self, by: MemberId, task: TaskId, id: FileId, is_removed: bool) -> Outcomes {
        self.living_task(by, task)?;
        let mut rows = self.said.files.iter();
        if let Some(ix) = rows.position(|it| it.task == task && it.it.file.id == id) {
            if !is_removed && self.count_files(task) >= limits::TASK_FILES {
                return Err(FULL);
            }
            if self.said.files[ix].is_removed != is_removed {
                self.said.files[ix].is_removed = is_removed;
                self.touch(task);
            }
            return Ok(());
        }
        let mut comments = self.said.comments.values();
        let kept = comments.find(|it| {
            let has_it = it.it.files.iter().any(|it| it.id == id);
            has_it && it.it.task == task && it.it.author == by && !it.is_deleted
        });
        let comment = kept.ok_or(Unavailable)?.it.clone();
        let pair = (comment.id, id);
        if self.said.removed.contains(&pair) == is_removed {
            return Ok(());
        }
        if is_removed {
            let left = self.comment_record(comment.id).ok_or(Unavailable)?;
            if left.body.is_empty() && left.files.len() == 1 {
                return Err(Unavailable);
            }
            self.said.removed.insert(pair);
        } else {
            self.said.removed.remove(&pair);
        }
        self.note_comment(comment.id, false, false);
        Ok(())
    }

    // New tasks, and what happened to them

    pub(super) fn begin_task(&mut self, by: MemberId, task: &Task, origin: Option<Origin>) {
        if self.work.kind(task.stage) == StageKind::Done {
            self.said.finished.insert(task.id, real_time());
        }
        let what = match origin {
            Some(Origin::Task { task }) if self.sees_task(by, task) => {
                let it = &self.tasks[&task].it;
                let (project, number) = (it.project, it.number);
                let of = Some(KeyIn { project, number });
                Happened::Copied { of }
            }
            Some(Origin::Template { template }) => {
                let template = self.template_record(template);
                let template = template.filter(|it| it.project == task.project);
                template.map_or(Happened::Created, |it| Happened::FromTemplate {
                    name: it.name,
                })
            }
            _ => Happened::Created,
        };
        self.write_down(by, task.id, what);
    }

    fn write_down(&mut self, by: MemberId, task: TaskId, what: Happened) {
        let mut own = self.said.changes.iter().filter(|it| it.task == task);
        let number = own.next_back().map_or(1, |it| it.number + 1);
        self.said.changes.push(TaskChange {
            task,
            number,
            by,
            at: real_time(),
            what,
            rule: None,
        });
    }

    pub(super) fn fill_more(&mut self, by: MemberId, id: TaskId, details: &NewDetails) -> Outcomes {
        if let Some(repeat) = details.repeat {
            let is_done = self.work.kind(self.tasks[&id].it.stage) == StageKind::Done;
            if is_done {
                return Err(Unavailable);
            }
            self.said.repeats.insert(id, repeat);
        }
        if details.files.len() > limits::TASK_FILES {
            return Err(Invalid);
        }
        for file in &details.files {
            let rows = self.said.files.iter().filter(|it| !it.is_removed);
            let mut rows = rows.filter(|it| it.it.file.id == *file);
            let known = rows.find(|it| self.sees_task(by, it.task));
            let known = known.map(|it| it.it.file.clone());
            let files = match known {
                Some(file) => vec![file],
                None => self.take_uploads(by, &[*file])?,
            };
            self.put_files(by, id, files);
        }
        Ok(())
    }

    /// Whether nobody else had to do with it, as far as it is in this file.
    pub(super) fn is_only_mine(&self, by: MemberId, id: TaskId) -> bool {
        let mut files = self.said.files.iter().filter(|it| it.task == id);
        let mut changes = self.said.changes.iter().filter(|it| it.task == id);
        let comments = self.living_comments(id);
        let mut messages = self.messages.values();
        files.all(|it| it.is_removed || it.it.by == by)
            && comments.iter().all(|it| {
                let mut reactions = it.reactions.iter().flat_map(|it| &it.by);
                it.author == by && reactions.all(|it| *it == by)
            })
            && changes.all(|it| it.by == by)
            && !messages.any(|it| {
                let link = it.it.task.as_ref();
                !it.is_deleted && link.is_some_and(|it| it.task == id)
            })
    }

    // Templates

    fn free_name(&self, project: ProjectId, name: &str, but: TemplateId) -> Outcomes<String> {
        let name = limits::clean_title(name);
        if name.is_empty() || !limits::fits(&name, limits::TEMPLATE_NAME) {
            return Err(Invalid);
        }
        let mut others = self
            .said
            .templates
            .values()
            .filter(|it| it.it.project == project && !it.is_deleted && it.it.id != but);
        let is_taken = others.any(|it| is_same_name(&it.it.name, &name));
        if is_taken { Err(TAKEN) } else { Ok(name) }
    }

    fn save_template(&mut self, by: MemberId, new: &NewTemplate) -> Outcomes {
        self.can_set_up(by, new.project)?;
        if self.said.templates.contains_key(&new.id) {
            return Err(Unavailable);
        }
        let name = self.free_name(new.project, &new.name, new.id)?;
        let wholes = new.plans.iter().enumerate().all(|(ix, plan)| {
            plan.whole.is_none_or(|whole| {
                let whole = whole as usize;
                whole < ix && new.plans[whole].whole.is_none()
            })
        });
        if new.plans.is_empty() || new.plans.len() > limits::TASKS_AT_ONCE || !wholes {
            return Err(Invalid);
        }
        let mut plans = new.plans.clone();
        if self.projects[&new.project].1.is_none() {
            let is_shared = |tag: &wire::TagId| {
                let row = self.work.tags.get(tag);
                row.is_none_or(|it| it.keeper.is_none())
            };
            for plan in &mut plans {
                plan.tags.retain(is_shared);
            }
        }
        let it = Template {
            id: new.id,
            project: new.project,
            name,
            plans,
        };
        let is_deleted = false;
        self.said.templates.insert(new.id, Kept { it, is_deleted });
        let scope = Some(Scope::Project { id: new.project });
        self.note(RecordKey::Template { id: new.id }, None, scope);
        Ok(())
    }

    fn change_template(
        &mut self,
        by: MemberId,
        id: TemplateId,
        change: impl FnOnce(&Self, &mut Kept<Template>) -> Outcomes,
    ) -> Outcomes {
        let mut kept = self.said.templates.get(&id).ok_or(Unavailable)?.clone();
        self.can_set_up(by, kept.it.project)?;
        let (was_deleted, old) = (kept.is_deleted, kept.it.name.clone());
        change(self, &mut kept)?;
        if (was_deleted, &old) != (kept.is_deleted, &kept.it.name) {
            let id = kept.it.project;
            let scope = Some(Scope::Project { id });
            let (before, after) = (
                scope.filter(|_| !was_deleted),
                scope.filter(|_| !kept.is_deleted),
            );
            self.note(RecordKey::Template { id: kept.it.id }, before, after);
            self.said.templates.insert(kept.it.id, kept);
        }
        Ok(())
    }

    // Links

    pub(super) fn share(&self, by: MemberId, task: TaskId) -> Outcomes<TaskLink> {
        let kept = self.tasks.get(&task).ok_or(Unavailable)?;
        let (project, keeper) = &self.projects[&kept.it.project];
        if !self.sees_task(by, task) || keeper.is_some() {
            return Err(Unavailable);
        }
        Ok(TaskLink {
            task,
            project: project.id,
            was: Some(TaskName {
                key: format!("{}-{}", project.prefix, kept.it.number),
                title: kept.it.title.clone(),
            }),
        })
    }

    fn link(
        &mut self,
        by: MemberId,
        id: MessageId,
        task: Option<TaskId>,
        only_if: Option<LinkIs>,
    ) -> Outcomes {
        let kept = self.messages.get(&id).ok_or(Unavailable)?;
        self.can_write(by, kept.it.conversation)?;
        let is_text = matches!(kept.it.content, MessageContent::Text { .. });
        if kept.is_deleted || !is_text || kept.it.shares_task {
            return Err(Unavailable);
        }
        let to = match task {
            Some(task) => {
                let project = self.living_task(by, task)?.project;
                if self.projects[&project].1.is_some() {
                    return Err(Unavailable);
                }
                let was = None;
                Some(TaskLink { task, project, was })
            }
            None => None,
        };
        let held = kept.it.task.as_ref().map(|it| it.task);
        let now = held.filter(|it| self.is_there(*it));
        let is_meant = only_if.is_none_or(|it| it.task == now || it.task == held);
        if !is_meant || held == task {
            return Ok(());
        }
        let scope = Some(Scope::Conversation {
            id: kept.it.conversation,
        });
        self.messages.get_mut(&id).expect("it").it.task = to;
        for task in [held, task].into_iter().flatten() {
            self.touch(task);
        }
        self.note(RecordKey::Message { id }, scope, scope);
        Ok(())
    }

    pub(super) fn said(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            _ if !self.said.is_on => Err(Unsupported),
            Command::AddComment(new) => self.add_comment(by, new),
            Command::EditComment { comment, body } => self.edit_comment(by, *comment, body),
            Command::DeleteComment { comment } => self.set_comment(by, *comment, true),
            Command::RestoreComment { comment } => self.set_comment(by, *comment, false),
            Command::ReactToComment {
                comment,
                emoji,
                is_on,
            } => self.react_to_comment(by, *comment, emoji, *is_on),
            Command::AddTaskFiles { task, files } => self.add_files(by, *task, files),
            Command::RemoveTaskFile { task, file } => self.set_file(by, *task, *file, true),
            Command::RestoreTaskFile { task, file } => self.set_file(by, *task, *file, false),
            Command::LinkMessage {
                message,
                task,
                only_if,
            } => self.link(by, *message, *task, *only_if),
            Command::SaveTemplate(new) => self.save_template(by, new),
            Command::RenameTemplate {
                template,
                name,
                only_if,
            } => self.change_template(by, *template, |data, kept| {
                if kept.is_deleted {
                    return Err(Unavailable);
                }
                let name = data.free_name(kept.it.project, name, kept.it.id)?;
                if goes(&kept.it.name, &name, only_if.as_ref()) {
                    kept.it.name = name;
                }
                Ok(())
            }),
            Command::DeleteTemplate { template } => {
                self.change_template(by, *template, |_, kept| {
                    kept.is_deleted = true;
                    Ok(())
                })
            }
            Command::RestoreTemplate { template } => {
                self.change_template(by, *template, |data, kept| {
                    if kept.is_deleted {
                        let all = data.said.templates.values();
                        let others =
                            all.filter(|it| it.it.project == kept.it.project && !it.is_deleted);
                        let others: Vec<_> = others.map(|it| it.it.name.clone()).collect();
                        kept.it.name = work::free(&kept.it.name, &others);
                    }
                    kept.is_deleted = false;
                    Ok(())
                })
            }
            _ => Err(Unsupported),
        }
    }
}

/// Far from what the devices make in the time of a test.
fn mint(count: usize) -> u64 {
    (1 << 53) + count as u64
}
