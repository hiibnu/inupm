mod hostile;

use std::{
    collections::{BTreeSet, HashMap},
    time::Instant,
};

use super::*;
use crate::{
    Access, Amount, AppDraft, ApprovalDraft, ApprovalKind, Attention, CallEnd, ChannelDraft,
    ChatTab, ConversationId, Destination, DocHome, DraftPlace, Due, FieldKind, FieldValue,
    GoalPlan, InviteDraft, MeetingPlan, MemberId, MessagePath, NewFile, Placement, Presence,
    Priority, ProjectId, Quarter, ReactionKind, Relation, Repeat, RowOrder, SendPlace, Service,
    SetupChange, Shelf, TaskDraft, TaskId, TaskStatus, WorkspaceDraft, WorkspaceId, mock,
};

const FILES: &str = "/data/files";
const LAUNCH: ConversationId = ConversationId(1);
const PNG: &[u8] = b"\x89PNG a small picture";

fn files() -> &'static Path {
    Path::new(FILES)
}

/// A time to save at. Tests never look at the clock of the computer.
fn then() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

fn file_of(data: &Workspace) -> Vec<u8> {
    data.snapshot(files()).to_bytes(then(), &[])
}

fn back(data: &Workspace) -> Workspace {
    SavedFile::read(&file_of(data), files())
        .expect("a file of ours")
        .workspace
}

/// Everything that can be compared as text, which leaves out what has no order.
fn picture(data: &Workspace) -> String {
    let mut data = data.clone();
    store_files(&mut data);
    data.clock = WorkClock::starting_at(Moment::new(0, 0, 0));
    data.company.forget_moment();
    data.has_lost_call = false;
    let maps = (
        sorted(std::mem::take(&mut data.tasks)),
        sorted(std::mem::take(&mut data.step_log)),
        sorted(std::mem::take(&mut data.spent_numbers)),
        sorted(std::mem::take(&mut data.last_names)),
        sorted(std::mem::take(&mut data.member_ix)),
    );
    let parked: Vec<_> = std::mem::take(&mut data.parked);
    let parked: Vec<_> = parked.iter().map(picture).collect();
    let text = format!("{data:?}{maps:?}{parked:?}");
    // The clock says when this copy was made.
    let start = text.find("started: ").expect("a clock");
    let end = start + text[start..].find(" }, members").expect("the next field");
    format!("{}{}", &text[..start], &text[end..])
}

/// As if everything that was pasted had its file already.
fn store_files(data: &mut Workspace) {
    let messages = data
        .conversations
        .iter_mut()
        .flat_map(|it| &mut it.messages);
    let messages = messages.flat_map(|it| {
        let quote = it
            .quote
            .iter_mut()
            .flat_map(|it| &mut Arc::make_mut(it).files);
        let replies = it.replies.iter_mut().flat_map(|it| &mut it.files);
        it.files.iter_mut().chain(quote).chain(replies)
    });
    let tasks = data.tasks.values_mut().flat_map(|task| {
        let comments = task.comments.iter_mut().flat_map(|it| &mut it.files);
        task.files.iter_mut().map(|it| &mut it.file).chain(comments)
    });
    let drafts = data.drafts.iter_mut().flat_map(|it| &mut it.files);
    let scheduled = data.scheduled.iter_mut().flat_map(|it| &mut it.files);
    let waiting = drafts.chain(scheduled);
    for file in messages.chain(tasks).chain(waiting) {
        if let FileSource::Bytes(bytes) = &file.source {
            let name = kept_name(&file.name, bytes);
            file.source = FileSource::Path(files().join(&*name).into());
        }
    }
}

fn sorted<K: Ord, V>(map: HashMap<K, V>) -> Vec<(K, V)> {
    let mut entries: Vec<_> = map.into_iter().collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn assert_same(one: &Workspace, other: &Workspace) {
    let (one, other) = (picture(one), picture(other));
    if one != other {
        let at = one.bytes().zip(other.bytes()).position(|(a, b)| a != b);
        let at = at.unwrap_or(one.len().min(other.len())).saturating_sub(200);
        let part = |text: &str| text.chars().skip(at).take(400).collect::<String>();
        panic!("{}\n\nbecame\n\n{}", part(&one), part(&other));
    }
}

/// Numbers that look random and are the same in every run (`SplitMix64`).
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut it = self.0;
        it = (it ^ (it >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        it = (it ^ (it >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((it ^ (it >> 31)) % sides.max(1) as u64).expect("a small number")
    }

    fn coin(&mut self) -> bool {
        self.roll(2) == 0
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        let ix = self.roll(from.len());
        from.get(ix).cloned()
    }

    fn text(&mut self) -> String {
        const WORDS: [&str; 8] = [
            "rilis",
            "gudang 東",
            "@Rani",
            "faktur",
            "\"kutipan\"",
            "é",
            "nanti\nsore",
            "🙂",
        ];
        let words = (0..=self.roll(5)).filter_map(|_| self.pick(&WORDS));
        words.collect::<Vec<_>>().join(" ")
    }
}

/// Someone who does this and that.
struct Walk {
    data: Workspace,
    dice: Dice,
    /// What can still be taken back.
    undo: Vec<SetupChange>,
}

impl Walk {
    fn chat(&mut self) -> Option<ConversationId> {
        let chats: Vec<_> = self.data.joined_conversations().map(|it| it.id).collect();
        self.dice.pick(&chats)
    }

    fn message(&mut self) -> Option<MessagePath> {
        let chat = self.chat()?;
        let messages = &self.data.conversation(chat)?.messages;
        let recent = &messages[messages.len().saturating_sub(12)..];
        let id = recent.get(self.dice.roll(recent.len()))?.id;
        Some(MessagePath {
            chat,
            parent: None,
            id,
        })
    }

    fn task(&mut self) -> Option<TaskId> {
        let tasks: Vec<_> = self.data.tasks().map(|it| it.id).collect();
        self.dice.pick(&tasks)
    }

    fn person(&mut self) -> Option<MemberId> {
        let people: Vec<_> = self.data.members().iter().map(|it| it.id).collect();
        self.dice.pick(&people)
    }

    fn project(&mut self) -> Option<ProjectId> {
        let projects: Vec<_> = self.data.projects().iter().map(|it| it.id).collect();
        self.dice.pick(&projects)
    }

    fn later(&mut self) -> Moment {
        let minutes = 1 + self.dice.roll(6000);
        let minutes = u32::try_from(minutes).expect("a few days");
        self.data.now().plus_minutes(minutes)
    }

    fn step(&mut self) -> Option<()> {
        match self.dice.roll(10) {
            0..3 => self.talk(),
            3..6 => self.work(),
            6 => self.arrange(),
            7 => self.shape(),
            8 => self.aim(),
            _ => self.manage(),
        }
    }

    fn talk(&mut self) -> Option<()> {
        let text = self.dice.text();
        let path = self.message()?;
        match self.dice.roll(16) {
            0..3 => drop(self.data.post(path.chat, &text)),
            3 => drop(self.data.reply_also_in_chat(path.chat, path.id, &text)),
            4 => drop(self.data.reply(path.chat, path.id, &text)),
            5 => drop(self.data.toggle_reaction(path, &ReactionKind::Love)),
            6 => drop(self.data.edit_message(path, &text)),
            7 => {
                let gone = self.data.delete_message(path)?;
                if self.dice.coin() {
                    self.data.restore_message(&gone);
                }
            }
            8 => drop(self.data.set_draft(DraftPlace::Chat(path.chat), &text)),
            9 => {
                let at = self.later();
                let place = SendPlace {
                    chat: path.chat,
                    parent: None,
                    is_also_in_chat: false,
                };
                self.data.schedule(place, &text, at);
            }
            10 if self.dice.coin() => drop(self.data.pin(path)),
            10 => drop(self.data.save(path)),
            11 => {
                let connections = [
                    crate::Connection::Online,
                    crate::Connection::Offline,
                    crate::Connection::Failing,
                ];
                self.data.set_connection(self.dice.pick(&connections)?);
                self.data.deliver();
            }
            12 => {
                let person = self.person()?;
                self.data.say_by(path.chat, None, person, &text);
            }
            13 => {
                let cue = self.data.take_cue()?;
                self.data.answer_cue(cue);
            }
            14 => {
                self.data.start_call(path.chat)?;
                self.data.pick_up();
                self.data.let_one_join();
                if self.dice.coin() {
                    self.data.leave_call();
                }
            }
            _ => {
                let task = self.task()?;
                self.data
                    .share_task(task, Destination::Conversation(path.chat), &text);
            }
        }
        Some(())
    }

    fn work(&mut self) -> Option<()> {
        let (task, other) = (self.task()?, self.task()?);
        let (text, person) = (self.dice.text(), self.person()?);
        let at = self.later();
        match self.dice.roll(18) {
            0 => {
                let draft = TaskDraft {
                    title: text,
                    due: Some(Due::at(at)),
                    ..TaskDraft::blank(self.project()?, person)
                };
                self.data.create_task(&draft);
            }
            1 => {
                let gone = self.data.delete_task(task)?;
                if self.dice.coin() {
                    self.data.restore_task(&gone);
                }
            }
            2 => {
                let kinds = [
                    TaskStatus::InProgress,
                    TaskStatus::Done,
                    TaskStatus::Blocked,
                ];
                self.data.set_task_status(task, self.dice.pick(&kinds)?);
            }
            3 => drop(self.data.set_task_owner(task, person)),
            4 => drop(self.data.comment(task, &text)),
            5 => {
                self.data.add_step(task, &text);
                let step = self.data.task(task)?.steps.last()?.id;
                self.data.toggle_step(task, step);
                self.data.nudge_step(task, step, true);
                self.data.set_step_owner(task, step, Some(person));
            }
            6 => {
                let relations = [Relation::Blocks, Relation::BlockedBy, Relation::Related];
                let relation = self.dice.pick(&relations);
                self.data.set_relation(task, other, relation).ok()?;
            }
            7 => drop(self.data.create_subtask(task, &text)),
            8 => {
                let project = self.project()?;
                let change = self.data.move_to_project(task, project)?;
                if self.dice.coin() {
                    self.data.undo_place(&change);
                }
            }
            9 => drop(self.data.set_task_repeat(task, Some(Repeat::Monthly(31)))),
            10 => {
                let tag = self.data.tag_named(text.lines().next()?).ok()?;
                self.data.set_tagged(task, tag, true);
                let change = self.data.recolor_tag(tag, 5)?;
                if self.dice.coin() {
                    self.data.undo_tag_change(change);
                }
            }
            11 => {
                let project = self.project()?;
                let field = self.data.add_field(project, &text, FieldKind::Date).ok()?;
                self.data
                    .set_task_field(task, field, Some(FieldValue::Date(at.day())));
            }
            12 => {
                let group = crate::Group::Priority(Priority::Urgent);
                self.data.move_task(task, group, Placement::Before(other));
            }
            13 => {
                let (title, home) = (self.dice.text(), DocHome::Project(self.project()?));
                let doc = self.data.create_doc(home, &title, &text)?;
                self.data.write_doc(doc, &title, "## Baru\n\nIsi");
                self.data.comment_doc(doc, Some(0), &text);
            }
            14 => {
                let draft = ApprovalDraft {
                    kind: ApprovalKind::Purchase {
                        amount: Amount::whole(250_000),
                    },
                    title: text,
                    note: String::new(),
                    files: Vec::new(),
                    approvers: vec![person],
                    is_in_order: false,
                    task: Some(task),
                    chat: None,
                };
                let (id, _) = self.data.ask_approval(draft).ok()?;
                self.data
                    .answer_approval_by(id, person, false, "Belum perlu");
            }
            15 => drop(self.data.duplicate_task(task, &text, true)),
            16 => drop(self.data.save_task_as_template(task, &text)),
            _ => drop(self.data.describe_task(task, &text)),
        }
        Some(())
    }

    fn arrange(&mut self) -> Option<()> {
        let chat = self.chat()?;
        match self.dice.roll(12) {
            0 => {
                let section = self.data.create_section(&self.dice.text()).ok()?;
                self.data.move_to_section(chat, Some(section));
            }
            1 => {
                let is_starred = self.dice.coin();
                self.data.set_starred(chat, is_starred);
            }
            2 => drop(self.data.set_folded(Shelf::Channels, self.dice.coin())),
            3 => drop(self.data.set_row_order(Shelf::Chats, RowOrder::Recent)),
            4 => drop(self.data.set_chat_tab(chat, ChatTab::Files)),
            5 => {
                let until = self.later();
                self.data.mute_until(chat, until);
            }
            6 => drop(self.data.set_attention(chat, Attention::Mentions)),
            7 => {
                let until = self.later();
                self.data.set_quiet(until);
            }
            8 => {
                let items: Vec<_> = self.data.inbox.iter().map(|it| it.id).collect();
                let until = self.later();
                self.data.snooze(&[self.dice.pick(&items)?], until);
            }
            9 => {
                let until = self.later();
                self.data.set_my_status("Rapat", Some(until));
                self.data.set_my_presence(Presence::Focusing);
            }
            10 => drop(self.data.note_search(&self.dice.text())),
            _ => {
                let minutes = u32::try_from(self.dice.roll(400)).expect("some hours");
                mock::skip(&mut self.data, minutes);
                self.data.send_due();
            }
        }
        Some(())
    }

    /// Changes what a project offers.
    fn shape(&mut self) -> Option<()> {
        let project = self.project()?;
        let name = self.dice.roll(100_000).to_string();
        let tags: Vec<_> = self.data.used_tags().iter().map(|it| it.id).collect();
        let (tag, other) = (self.dice.pick(&tags)?, self.dice.pick(&tags)?);
        let stages: Vec<_> = self.data.stages(project).map(|it| it.id).collect();
        let stage = self.dice.pick(&stages)?;
        let fields: Vec<_> = self.data.fields(project).map(|it| it.id).collect();
        let field = self.dice.pick(&fields);
        let change = match self.dice.roll(11) {
            0 => {
                // Nothing has this tag, so another one may take its name.
                self.data.tag_named(&name).ok()?;
                let change = self.data.rename_tag(tag, &name).ok()??;
                if self.dice.roll(3) == 0 {
                    self.data.undo_tag_change(change);
                }
                None
            }
            1 => {
                let change = self.data.merge_tags(tag, other)?;
                if self.dice.coin() {
                    self.data.undo_tag_change(change);
                }
                None
            }
            2 => {
                let stage = self.data.add_stage(project, &name, TaskStatus::InReview);
                let task = self.task()?;
                self.data.set_task_stage(task, stage.ok()?);
                None
            }
            3 => self.data.rename_stage(stage, &name).ok()?,
            4 => {
                let color = u64::try_from(self.dice.roll(9)).ok();
                self.data.recolor_stage(stage, color)
            }
            5 => self.data.delete_stage(stage, self.dice.pick(&stages)?),
            6 => {
                let field = self.data.add_field(project, &name, FieldKind::Choice);
                let field = field.ok()?;
                let option = self.data.add_option(field, "satu").ok()??;
                self.data.add_option(field, "dua").ok()?;
                let task = self.task()?;
                let value = FieldValue::Choice(option);
                self.data.set_task_field(task, field, Some(value));
                self.data.rename_option(field, option, "tiga").ok()?
            }
            7 => self.data.rename_field(field?, &name).ok()?,
            8 => self.data.delete_field(field?),
            9 => {
                let scope = crate::Scope::Project(project);
                let mut setup = crate::ViewSetup::first(scope);
                setup.layout = crate::Layout::Board;
                setup.filter.tag = Some(tag);
                let view = self.data.save_view(scope, &name, &setup).ok()?;
                self.data.rename_view(view, "Lain").ok()?
            }
            _ => {
                let templates: Vec<_> = self.data.templates(project).map(|it| it.id).collect();
                let template = self.dice.pick(&templates)?;
                self.data.use_template(template);
                self.data.rename_template(template, &name).ok()?
            }
        };
        self.may_take_back(change);
        Some(())
    }

    /// Keeps a change, and takes back one of those from before.
    fn may_take_back(&mut self, change: Option<SetupChange>) {
        self.undo.extend(change);
        if self.dice.coin() && !self.undo.is_empty() {
            let ix = self.dice.roll(self.undo.len());
            let change = self.undo.swap_remove(ix);
            self.data.undo_setup(change);
        }
    }

    /// Sets goals, plans meetings, and writes documents.
    fn aim(&mut self) -> Option<()> {
        let (task, chat, person) = (self.task()?, self.chat()?, self.person()?);
        let (text, at) = (self.dice.text(), self.later());
        let quarter = Quarter::of(self.data.now());
        let goals: Vec<_> = self.data.goals(quarter).map(|it| it.id).collect();
        let goal = self.dice.pick(&goals);
        let docs: Vec<_> = self.data.all_docs().iter().map(|it| it.id).collect();
        let doc = self.dice.pick(&docs)?;
        let change = match self.dice.roll(9) {
            0 => {
                let result = |title: &str, measure| crate::KeyResult {
                    id: crate::ResultId::NEW,
                    title: title.into(),
                    measure,
                };
                let count = crate::Measure::Number {
                    from: Amount::whole(0),
                    to: Amount::whole(12),
                    unit: "gudang".into(),
                };
                let plan = GoalPlan {
                    title: "Sasaran".into(),
                    owner: person,
                    quarter,
                    results: vec![
                        result("Tugas", crate::Measure::Tasks),
                        result("Gudang", count),
                    ],
                    projects: Vec::new(),
                    tasks: vec![task],
                };
                self.data.save_goal(None, plan).ok()?.1
            }
            1 | 2 => {
                let is_linked = !self.data.goal(goal?)?.plan.tasks.contains(&task);
                self.data.link_goal_task(goal?, task, is_linked)
            }
            3 => {
                let status = self.dice.pick(&crate::GoalStatus::ALL)?;
                let values: Vec<_> = self.data.goal(goal?)?.plan.results.iter().collect();
                let values: Vec<_> = values.iter().map(|it| (it.id, Amount::whole(3))).collect();
                self.data.check_in(goal?, status, &text, &values)
            }
            4 => self.data.delete_goal(goal?),
            5 => {
                let plan = MeetingPlan {
                    title: "Rapat".into(),
                    at,
                    minutes: 30,
                    people: vec![person],
                    room: None,
                    note: text.into(),
                };
                let id = self.data.plan_meeting(chat, plan).ok()?;
                if self.dice.coin() {
                    self.data.cancel_meeting(id);
                }
                None
            }
            6 => {
                let first = self.data.doc(doc)?.versions().last()?.id;
                self.data.restore_version(doc, first);
                None
            }
            7 => {
                let comment = self.data.comment_doc(doc, None, &text)?;
                self.data.answer_doc_comment(doc, comment, "Ya");
                self.data.resolve_doc_comment(doc, comment, true);
                None
            }
            _ => {
                let team = self
                    .data
                    .create_team(&format!("tim {}", at.day()), &[person]);
                self.data.delete_team(team.ok()?);
                self.data.set_quiet_hours(crate::QuietHours::after_work());
                self.data.add_keyword(&text);
                None
            }
        };
        self.may_take_back(change);
        Some(())
    }

    fn manage(&mut self) -> Option<()> {
        let (chat, person) = (self.chat()?, self.person()?);
        let text = self.dice.text();
        match self.dice.roll(11) {
            10 => {
                let name = self.dice.roll(100_000).to_string();
                let prefix = self.data.suggest_prefix(&name);
                let made = self
                    .data
                    .create_project(&crate::ProjectDraft { name, prefix });
                let archived = self.project()?;
                self.data.set_project_archived(archived, true);
                if self.dice.coin() {
                    self.data.set_project_archived(archived, false);
                }
                self.data.rename_project(made.ok()?, &text).ok()?;
            }
            0 => {
                let draft = ChannelDraft {
                    name: text,
                    members: vec![person],
                    ..ChannelDraft::default()
                };
                self.data.create_channel(&draft).ok()?;
            }
            1 => {
                let change = self.data.set_archived(chat, true)?;
                self.data.undo_chat_change(&change);
            }
            2 => drop(self.data.add_people(chat, &[person])),
            3 => {
                let change = self.data.set_access(person, Access::Admin)?;
                self.data.undo_staff_change(&change);
            }
            4 => {
                self.data.deactivate(person)?;
                self.data.restore_member(person);
            }
            5 => {
                let name = self.dice.roll(1000);
                let draft = InviteDraft {
                    emails: format!("orang{name}@contoh.id"),
                    ..InviteDraft::default()
                };
                self.data.invite(&draft).ok()?;
            }
            6 => {
                let draft = AppDraft {
                    service: Service::Code,
                    name: text,
                    chat: Some(chat),
                };
                let (app, _) = self.data.add_app(&draft).ok()?;
                self.data.post_as_app(app, "Rilis selesai");
            }
            7 => {
                let rules: Vec<_> = self.data.rules().map(|it| it.id).collect();
                let rule = self.dice.pick(&rules)?;
                let is_on = self.dice.coin();
                self.data.switch_rule(rule, is_on);
            }
            8 => {
                let others = self.data.workspaces();
                let other = others.iter().find(|it| !it.is_open)?.id;
                self.data.switch_workspace(other);
            }
            _ => self.data.run_rules(),
        }
        Some(())
    }
}

fn wandered(seed: u64, steps: usize) -> Workspace {
    let mut walk = Walk {
        data: mock::workspace(),
        dice: Dice(seed),
        undo: Vec::new(),
    };
    let mut done = 0;
    for _ in 0..steps {
        done += usize::from(walk.step().is_some());
    }
    assert!(
        done > steps / 2,
        "only {done} of {steps} steps did something"
    );
    walk.data
}

#[test]
fn everything_comes_back_after_a_long_walk() {
    assert_same(&mock::workspace(), &back(&mock::workspace()));
    for seed in [7, 1234, 99_999] {
        let data = wandered(seed, 1500);
        let again = back(&data);
        assert_same(&data, &again);
        assert_eq!(data.snapshot(files()).sum(), again.snapshot(files()).sum());
    }
}

/// Every name that a file mentions: fields and variants.
fn names_in(file: &[u8]) -> BTreeSet<String> {
    let mut content = Reader::new(&file[10..], files()).expect("the head");
    content.number().expect("the clock");
    content.number().expect("the time");
    let mut body = Reader::new(content.raw().expect("the body"), files()).expect("its head");
    body.take_names().into_iter().map(str::to_owned).collect()
}

/// Otherwise a field could be lost and no walk would notice.
#[test]
fn the_walk_comes_by_what_is_rarely_used() {
    let names: BTreeSet<_> = [7, 1234, 99_999]
        .into_iter()
        .flat_map(|seed| names_in(&file_of(&wandered(seed, 1500))))
        .collect();
    for name in ["Link", "outnamed", "landed"] {
        assert!(names.contains(name), "{name}");
    }
}

#[test]
fn a_file_goes_on_where_it_stopped() {
    let mut walk = Walk {
        data: back(&wandered(42, 300)),
        dice: Dice(43),
        undo: Vec::new(),
    };
    for _ in 0..300 {
        walk.step();
    }
    assert_same(&walk.data, &back(&walk.data));
}

/// Without the long history, so that many files can be tried.
fn small() -> Workspace {
    let mut data = mock::workspace();
    for chat in &mut data.conversations {
        let most = chat.messages.len().min(12);
        chat.messages.truncate(most);
    }
    data
}

#[test]
fn a_file_that_was_cut_off_is_refused() {
    let file = file_of(&small());
    let ends = (0..file.len())
        .step_by(997)
        .chain(file.len() - 40..file.len());
    for end in ends.chain(0..40) {
        let damage = SavedFile::read(&file[..end], files()).expect_err("a part");
        assert_eq!(damage, FileDamage::Broken, "after {end} bytes");
    }
}

#[test]
fn a_changed_byte_is_noticed_and_never_panics() {
    let file = file_of(&small());
    let mut dice = Dice(5);
    let places = (0..200).map(|_| dice.roll(file.len())).collect::<Vec<_>>();
    for at in places.into_iter().chain(0..60) {
        let mut file = file.clone();
        file[at] ^= 0x10;
        SavedFile::read(&file, files()).expect_err("a changed file");
        // As if the sum were right as well.
        let end = file.len() - 8;
        let sum = sum(&file[..end]).to_le_bytes();
        file[end..].copy_from_slice(&sum);
        // Either is fine, as long as it answers.
        _ = SavedFile::read(&file, files());
    }
    assert_eq!(
        SavedFile::read(b"", files()).err(),
        Some(FileDamage::Broken)
    );
    let text = SavedFile::read(b"catatan rapat hari ini", files());
    assert_eq!(text.err(), Some(FileDamage::Broken));
}

fn with_name(file: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let at = file.windows(from.len()).position(|it| it == from);
    let at = at.expect("a field of this name");
    let mut file = file.to_vec();
    file[at..at + to.len()].copy_from_slice(to);
    let end = file.len() - 8;
    let sum = sum(&file[..end]).to_le_bytes();
    file[end..].copy_from_slice(&sum);
    file
}

#[test]
fn another_version_can_be_read_and_a_later_format_is_told_apart() {
    let mut data = small();
    data.note_search("anggaran");
    // As if this version had renamed a field: it knows nothing of the old one,
    // and the new one is missing.
    let file = with_name(&file_of(&data), b"recent_searches", b"former_searches");
    let old = SavedFile::read(&file, files())
        .expect("an old file")
        .workspace;
    assert_eq!(old.recent_searches.len(), 0);
    data.recent_searches.clear();
    assert_same(&data, &old);

    let mut file = file_of(&data);
    file[MAGIC.len()] += 1;
    assert_eq!(
        SavedFile::read(&file, files()).err(),
        Some(FileDamage::Newer)
    );
}

#[test]
fn a_pasted_picture_becomes_a_file_of_its_own() {
    let mut data = mock::workspace();
    let pasted = NewFile::from_bytes("Tempelan.png", PNG);
    let own = NewFile {
        name: "laporan.pdf".into(),
        size: 9,
        source: FileSource::Path(Path::new("/Users/ani/laporan.pdf").into()),
    };
    let place = DraftPlace::Chat(LAUNCH);
    data.attach(place, vec![pasted.clone(), pasted, own.clone()]);

    let snapshot = data.snapshot(files());
    let new = snapshot
        .pasted
        .iter()
        .find(|it| it.bytes.as_deref() == Some(PNG));
    let name = new.expect("one picture").name.clone();
    assert!(name.ends_with(".png"), "{name}");

    let again = back(&data);
    let sources: Vec<_> = again
        .draft(place)
        .expect("the draft")
        .files
        .iter()
        .collect();
    let kept = FileSource::Path(files().join(&*name).into());
    let sources: Vec<_> = sources.into_iter().map(|it| it.source.clone()).collect();
    assert_eq!(sources, [kept.clone(), kept, own.source]);

    // It stays the same file, also in a folder of another name.
    let second = again.snapshot(files());
    assert_eq!(second.sum(), snapshot.sum());
    let known = second.pasted.iter().find(|it| it.name == name);
    assert_eq!(known.expect("the picture").bytes, None);

    let file = snapshot.to_bytes(then(), &[(name.clone(), PNG.into())]);
    let moved = SavedFile::read(&file, Path::new("/elsewhere")).expect("an export");
    assert_eq!(moved.pasted, [(name, PNG.into())]);
    let file = snapshot.to_bytes(then(), &[("../keluar.png".into(), PNG.into())]);
    SavedFile::read(&file, files()).expect_err("a name that leaves the folder");
}

fn after(data: &Workspace, away: u64) -> (Workspace, usize) {
    let file = SavedFile::read(&file_of(data), files()).expect("a file");
    file.resume(then() + Duration::from_secs(away))
}

#[test]
fn the_clock_goes_on_by_the_time_that_passed() {
    let data = mock::workspace();
    let now = data.now();
    assert_eq!(after(&data, 0).0.now(), now);
    assert_eq!(after(&data, 3 * HOUR).0.now(), now.plus_minutes(180));
    let (data, _) = after(&data, 2 * 24 * HOUR);
    assert_eq!(data.now().day(), now.day() + 2);
    let other = data.parked[0].now();
    assert_eq!(other, data.now());

    // The clock of the computer was set back, or is wrong by years.
    let file = SavedFile::read(&file_of(&data), files()).expect("a file");
    assert_eq!(file.resume(UNIX_EPOCH).0.now(), data.now());
    let (late, _) = after(&data, 40 * 366 * 24 * HOUR);
    assert_eq!(late.now().day(), data.now().day() + 366);
}

#[test]
fn seconds_are_not_lost_by_restarting() {
    let mut data = mock::workspace();
    let now = data.now();
    for _ in 0..4 {
        data = after(&data, 20).0;
    }
    assert_eq!(data.now(), now.plus_minutes(1));
}

#[test]
fn what_became_due_meanwhile_happens_at_the_start() {
    let mut data = mock::workspace();
    data.scheduled.clear();
    let place = SendPlace {
        chat: LAUNCH,
        parent: None,
        is_also_in_chat: false,
    };
    let now = data.now();
    data.schedule(place, "kedua", now.plus_minutes(90))
        .expect("it");
    data.schedule(place, "pertama", now.plus_minutes(30))
        .expect("it");
    data.schedule(place, "besok", now.plus_minutes(1500))
        .expect("it");
    data.mute_until(LAUNCH, now.plus_minutes(60));
    data.set_quiet(now.plus_minutes(60));
    let news = data
        .inbox
        .iter()
        .find(|it| !it.is_cleared)
        .expect("news")
        .id;
    data.snooze(&[news], now.plus_minutes(60));

    let (soon, sent) = after(&data, 60);
    assert_eq!(sent, 0);
    assert!(soon.conversation(LAUNCH).expect("it").muted_until.is_some());

    let (data, sent) = after(&data, 2 * HOUR);
    assert_eq!(sent, 2);
    let chat = data.conversation(LAUNCH).expect("it");
    let last: Vec<_> = chat.messages.iter().rev().take(2).collect();
    assert_eq!((&*last[1].body, &*last[0].body), ("pertama", "kedua"));
    assert_eq!(data.scheduled.len(), 1);
    assert_eq!(chat.muted_until, None);
    assert_eq!(data.quiet_until(data.me()), None);
    let item = data.inbox.iter().find(|it| it.id == news).expect("it");
    assert!(item.shown_at() > now && !item.is_snoozed(data.now()));
}

#[test]
fn a_call_does_not_outlive_the_application() {
    let mut data = mock::workspace();
    data.leave_call();
    let id = data.start_call(LAUNCH).expect("a call");
    data.pick_up();
    let began = data.now();
    let (data, _) = after(&data, 5 * HOUR);
    assert!(data.my_call().is_none());
    let call = data.call(id).expect("the call");
    assert_eq!(call.state, CallState::Over(CallEnd::Talked));
    assert_eq!(call.ended, Some(began));
    assert!(data.calls.iter().all(|call| !call.is_running()));
}

#[test]
fn an_empty_workspace_comes_back_too() {
    let mut data = mock::workspace();
    let draft = WorkspaceDraft {
        name: "Toko Kue".into(),
        emails: String::new(),
        channel: "umum".into(),
        project: "Pembukaan".into(),
    };
    let id = data.create_workspace(&draft).expect("a workspace");
    let again = back(&data);
    assert_same(&data, &again);
    assert_eq!((again.id(), again.workspaces().len()), (id, 3));
    assert_ne!(id, WorkspaceId(1));
}

/// Run it in a release build: `cargo test --release -- --ignored --nocapture`.
#[test]
#[ignore = "measures time"]
fn how_long_it_takes() {
    let mut data = mock::workspace();
    mock::add_tasks(&mut data, ProjectId(1), 5000);
    let time = |what: &str, work: &mut dyn FnMut()| {
        let start = Instant::now();
        (0..20).for_each(|_| work());
        println!("{what}: {:?}", start.elapsed() / 20);
    };
    let file = file_of(&data);
    println!("size: {} bytes", file.len());
    time("clone", &mut || drop(data.clone()));
    time("snapshot", &mut || drop(data.snapshot(files())));
    time("file", &mut || drop(file_of(&data)));
    time("read", &mut || drop(SavedFile::read(&file, files())));
    time("sample", &mut || drop(mock::workspace()));
}

/// A clock that began this long ago, on a computer that slept a part of it.
fn after_sleep(data: &Workspace, seconds: u64) -> Workspace {
    let mut data = data.clone();
    assert!(data.catch_up(SystemTime::now() + Duration::from_secs(seconds + 1)));
    data
}

#[test]
fn the_clock_makes_up_for_sleep() {
    let mut data = mock::workspace();
    data.scheduled.clear();
    let now = data.now();
    let place = SendPlace {
        chat: LAUNCH,
        parent: None,
        is_also_in_chat: false,
    };
    data.schedule(place, "malam", now.plus_minutes(90))
        .expect("it");
    assert!(!data.catch_up(SystemTime::now()), "it did not sleep");
    assert!(!data.catch_up(UNIX_EPOCH), "the clock was set back");
    assert_eq!(data.now(), now);

    let mut woken = after_sleep(&data, 8 * HOUR);
    assert_eq!(woken.now(), now.plus_minutes(480));
    assert_eq!(woken.scheduled.len(), 0);
    let last = woken.conversation(LAUNCH).expect("it").messages.last();
    assert_eq!(&*last.expect("a message").body, "malam");
    assert!(!woken.catch_up(SystemTime::now()), "only once");
    // A clock that is wrong by years.
    let late = after_sleep(&data, 40 * 366 * 24 * HOUR);
    assert_eq!(late.now().day(), now.day() + 366);
}

#[test]
fn no_call_lasts_through_a_long_sleep() {
    let mut data = mock::workspace();
    let id = data.start_call(ConversationId(3)).expect("a call");
    let begun = data.now();
    assert!(after_sleep(&data, HOUR).my_call().is_some());
    let woken = after_sleep(&data, 8 * HOUR);
    assert!(woken.my_call().is_none());
    let call = woken.calls.iter().find(|call| call.id == id);
    let ended = call.and_then(|call| call.ended).expect("it ended");
    assert!(ended <= begun.plus_minutes(1), "nobody talked meanwhile");

    data.leave_call();
    data.ring_by(MemberId(2)).expect("it rings");
    assert!(after_sleep(&data, 120).incoming_call().is_none());
}

#[test]
fn nothing_goes_out_while_nobody_is_signed_in() {
    let mut data = mock::workspace();
    data.scheduled.clear();
    let place = SendPlace {
        chat: LAUNCH,
        parent: None,
        is_also_in_chat: false,
    };
    data.schedule(place, "nanti", data.now().plus_minutes(30))
        .expect("it");
    data.sign_out();
    let (mut data, sent) = after(&data, 2 * HOUR);
    assert_eq!((sent, data.scheduled.len()), (0, 1));
    // No timer waits for a time that has passed.
    assert_eq!(data.next_send(), None);
    assert!(mock::sign_in(&mut data, mock::ACCOUNT));
    assert_eq!(data.scheduled.len(), 0);
}

#[test]
fn many_days_away_do_not_flood_anyone() {
    // A rule by time, a repeat, a meeting, and a status that ends are in the
    // sample and in the walk.
    let busy = wandered(5, 3000);
    for data in [mock::workspace(), busy] {
        let count = |data: &Workspace| {
            let messages = data.conversations.iter().map(|it| it.messages.len());
            (messages.sum::<usize>(), data.tasks.len(), data.inbox.len())
        };
        let before = count(&data);
        let planned = data.scheduled.len();
        for days in [3, 60, 366, 4000] {
            let (late, sent) = after(&data, days * 24 * HOUR);
            assert!(sent <= planned);
            let then = count(&late);
            println!("{days}: {before:?} {then:?}, {sent} sent");
            assert!(then.0 <= before.0 + planned + 45, "{before:?} {then:?}");
            assert!(then.1 <= before.1 + 45, "{before:?} {then:?}");
            assert!(then.2 <= before.2 + planned + 45, "{before:?} {then:?}");
            // Starting again right away brings nothing new.
            assert_eq!(count(&after(&late, 60).0), then);
        }
    }
}

#[test]
fn a_file_from_before_accounts_belongs_to_the_sample() {
    let mut data = mock::workspace();
    data.create_workspace(&WorkspaceDraft {
        name: "Toko".into(),
        emails: String::new(),
        channel: "umum".into(),
        project: "Satu".into(),
    })
    .expect("a workspace");
    let open = data.id();
    // Such a file has none of this, and any address could be in.
    data.owner = "".into();
    data.opened = 0;
    data.account.email = "siapa@contoh.example".into();
    for other in &mut data.parked {
        (other.owner, other.opened) = ("".into(), 0);
    }
    let mut file = file_of(&data);
    let end = file.len() - 8;
    file[MAGIC.len()] = 1;
    let told = sum(&file[..end]).to_le_bytes();
    file[end..].copy_from_slice(&told);

    let next = SavedFile::read(&file, files()).expect("a file").workspace;
    assert_eq!((next.id(), next.is_signed_in()), (open, true));
    assert_eq!(&**next.account_email(), mock::ACCOUNT);
    assert_eq!(next.workspaces().len(), 3);
}

#[test]
fn every_account_comes_back_with_its_own() {
    let mut data = mock::workspace();
    let sekar = "sekar@studiokemasan.example";
    let code = data.request_code(sekar, None, Instant::now());
    let who = data.check_code(&mut code.expect("a code"), "123456");
    let who = who.expect("a proof");
    let invitation = data.found_by(&who).invitations[0].id;
    let profile = crate::Profile {
        name: "Sekar".into(),
        look: data.members[2].look,
        photo: Some(photo()),
    };
    data.accept_invitation(&who, invitation, Some(&profile), "umum")
        .expect("a workspace");
    let mut next = back(&data);
    assert_eq!(picture(&next), picture(&data));
    assert!(next.is_signed_in());
    assert_eq!(&**next.account_email(), sekar);
    next.sign_out();
    let mut next = back(&next);
    assert!(!next.is_signed_in());
    assert!(mock::sign_in(&mut next, mock::ACCOUNT));
    assert_eq!(next.workspaces().len(), 2);
}

#[test]
fn a_count_without_room_for_another_is_damage() {
    let mut data = mock::workspace();
    data.opened = u64::MAX;
    let read = SavedFile::read(&file_of(&data), files());
    assert_eq!(read.err(), Some(FileDamage::Broken));
    let mut data = mock::workspace();
    data.parked[0].opened = u64::MAX;
    let read = SavedFile::read(&file_of(&data), files());
    assert_eq!(read.err(), Some(FileDamage::Broken));
}

fn photo() -> crate::Picture {
    crate::Picture::read(b"\xff\xd8\xffFOTO-SEKAR".to_vec()).expect("a picture")
}

#[test]
fn a_photo_is_kept_until_it_is_removed() {
    let mut data = mock::workspace();
    data.set_my_photo(photo());
    let file = file_of(&data);
    let holds = |file: &[u8]| file.windows(10).any(|it| it == b"FOTO-SEKAR");
    assert!(holds(&file));
    let mut next = back(&data);
    let me = next.member(next.me()).expect("me");
    assert_eq!(me.photo, Some(photo()));
    next.remove_my_photo().expect("a photo");
    assert!(!holds(&file_of(&next)));
}

#[test]
fn a_file_without_anyone_signed_in_to_a_server_opens_again() {
    let mut data = small();
    let known = data.id();
    data.open_vacant();
    let mut back = back(&data);
    assert!(back.is_on_server() && back.members().is_empty());
    assert!(
        back.holds_workspace(known),
        "the one of this computer stays"
    );
    back.forget_servers();
    assert!(back.members().is_empty());
}
