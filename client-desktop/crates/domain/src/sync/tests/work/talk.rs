//! What is said about tasks, files, rhythms, templates, and links: by three
//! people in any order, and one after the other where the order matters.

use inupm_protocol::{Command, RecordKey, RefusalReason};

use super::{
    super::{
        chat, draft,
        server::{BUDI, GENERAL, MONEY, OWN, STORE},
        walk::Dice,
    },
    *,
};
use crate::{
    CommentId, ConversationId, DeletedComment, DeletedMessage, Destination, FilePlace, MessageId,
    MessagePath, NewFile, OnScreen, Past, ProjectId, ReactionKind, RemovedFile, Repeat,
    SetupChange, TaskStatus, Workspace, sync::UnsentPlace,
};

const SHOP: ProjectId = ProjectId(STORE);

impl Client {
    /// Opens everything, so that everything has to be loaded.
    pub fn look_everywhere(&mut self) {
        let ids = self.root.task_order.clone();
        let there = ids.iter().filter(|id| self.root.task(**id).is_some());
        let tasks = there.flat_map(|id| [OnScreen::Task(*id), OnScreen::History(*id)]);
        let chats = [GENERAL, MONEY].map(|id| OnScreen::TasksIn(chat(id)));
        let looks = tasks.chain(chats).collect();
        self.act(|it| it.look_at(looks));
    }

    /// What was said about the work, as text.
    pub fn talk(&self) -> String {
        let data = &self.root;
        let mut out = String::new();
        let mut line = |text: String| writeln!(out, "{text}").expect("room");
        for project in &data.projects {
            let mut templates: Vec<_> = data.templates(project.id).collect();
            templates.sort_by_key(|it| it.id);
            for template in templates {
                let mut template = template.clone();
                // The steps of a plan are no steps yet.
                let steps = template.plans.iter_mut().flat_map(|it| &mut it.steps);
                steps.for_each(|it| it.0.id = crate::StepId(0));
                line(format!("{template:?}"));
            }
        }
        for id in &data.task_order {
            let Some(task) = data.task(*id) else {
                continue;
            };
            let next = data.next_of(*id).map(|it| it.id);
            line(format!("{id:?} {:?} next {next:?}", task.repeat()));
            for it in &task.files {
                line(format!("  {:?} {} {:?}", it.file.id, it.file.name, it.by));
            }
            let count = task.comment_count();
            line(format!("  {count} comments {:?}", task.comment_window()));
            for it in &task.comments {
                let files: Vec<_> = it.files.iter().map(|it| it.id).collect();
                let more = (
                    it.is_edited,
                    it.answers,
                    files,
                    &it.reactions,
                    it.is_waiting,
                );
                line(format!(
                    "  {:?} {:?} {} {more:?}",
                    it.id, it.author, it.body
                ));
                if let Some(id) = it.answers {
                    let answered = task.answered(id).map(|it| &it.body);
                    line(format!("    answers {answered:?}"));
                }
            }
            line(format!("  past {:?}", data.past_of(*id)));
            line(format!("  about {:?}", data.talk_about(*id)));
            let shown = data.messages_about(*id).into_iter();
            let shown: Vec<_> = shown.map(|(path, _)| path.id).collect();
            line(format!("  shown {shown:?}"));
        }
        for id in [GENERAL, MONEY].map(chat) {
            let messages = data.conversation(id).into_iter();
            for it in messages.flat_map(|it| &it.messages) {
                line(format!(
                    "{:?} {} {:?} {:?}",
                    it.id, it.body, it.task, it.shared
                ));
            }
            let tasks = data.windows.sheets.tasks_in.get(&id);
            let mut tasks: Vec<_> = tasks.into_iter().flatten().collect();
            tasks.sort();
            line(format!("{id:?} about {tasks:?}"));
        }
        out
    }
}

/// All hold the same as someone who comes with nothing and opens everything.
pub fn assert_same_talk(server: &mut Server, clients: &mut [&mut Client]) {
    for client in clients {
        client.look_everywhere();
        client.settle(server);
        let mut fresh = Client::new(client.me, server);
        fresh.look_everywhere();
        fresh.settle(server);
        let (own, wanted) = (client.talk(), fresh.talk());
        for (ix, (own, wanted)) in own.lines().zip(wanted.lines()).enumerate() {
            assert_eq!(own, wanted, "line {ix} for member {}", client.me);
        }
        assert_eq!(own.len(), wanted.len());
    }
}

/// What a person can still take back.
pub enum Said {
    Comment(DeletedComment),
    File(RemovedFile),
    Template(SetupChange),
    Link(ConversationId, MessageId, TaskId),
    Unlink(ConversationId, MessageId, TaskId),
    Message(DeletedMessage),
}

/// Does one of the things that there are to do. The texts are new each time.
pub fn say(dice: &mut Dice, data: &mut Workspace, taken: &mut Vec<Said>, text: &str) {
    let there = data.task_order.iter().copied();
    let there: Vec<_> = there.filter(|id| data.task(*id).is_some()).collect();
    let Some(id) = dice.pick(&there) else {
        return;
    };
    let task = data.task(id).expect("it was picked");
    let comments: Vec<_> = task.comments.iter().map(|it| it.id).collect();
    let comment = dice.pick(&comments);
    match (dice.roll(22), comment) {
        (0..=2, answers) => {
            let answers = answers.filter(|_| dice.roll(2) == 0);
            data.answer_comment(id, answers, text);
        }
        (3, _) => {
            let files = data.name_files(vec![new_file(text)]);
            let body = if dice.roll(2) == 0 { text } else { "" };
            data.answer_comment_with(id, None, body, files);
        }
        (4, Some(comment)) => _ = data.edit_comment(id, comment, text),
        (5, Some(comment)) => {
            taken.extend(data.delete_comment(id, comment).map(Said::Comment));
        }
        (6, Some(comment)) => {
            let kind = dice.pick(&[ReactionKind::Agree, ReactionKind::Love]);
            data.toggle_comment_reaction(id, comment, kind.expect("one"));
        }
        (7, Some(comment)) => take_file(dice, data, taken, FilePlace::Comment(id, comment)),
        (8, _) => take_file(dice, data, taken, FilePlace::Task(id)),
        (9, _) => _ = data.attach_to_task(id, vec![new_file(text)]),
        (10 | 11, _) => {
            let to = dice.pick(&[Some(Repeat::Daily), Some(Repeat::Monthly(31)), None]);
            data.set_task_repeat(id, to.flatten());
        }
        (12, _) => template(dice, data, taken, id),
        (13..=15, _) => link(dice, data, taken, id),
        (16, _) => {
            let to = dice.pick(&[GENERAL, MONEY]).expect("one");
            let note = if dice.roll(2) == 0 { text } else { "" };
            data.share_task(id, Destination::Conversation(chat(to)), note);
        }
        (17, _) => {
            if let Some(path) = a_message(dice, data) {
                taken.extend(data.delete_message(path).map(Said::Message));
            }
        }
        _ => {
            if !taken.is_empty() {
                let ix = dice.roll(taken.len());
                take_back(data, taken.swap_remove(ix));
            }
        }
    }
}

fn new_file(name: &str) -> NewFile {
    NewFile::from_bytes(format!("{name}.txt"), *b"isi")
}

fn take_file(dice: &mut Dice, data: &mut Workspace, taken: &mut Vec<Said>, place: FilePlace) {
    let files: Vec<_> = data.files_at(place).iter().map(|it| it.id).collect();
    if let Some(file) = dice.pick(&files) {
        taken.extend(data.remove_file(place, file).map(Said::File));
    }
}

fn template(dice: &mut Dice, data: &mut Workspace, taken: &mut Vec<Said>, id: TaskId) {
    let project = data.task(id).expect("it was picked").project;
    let known: Vec<_> = data.templates(project).map(|it| it.id).collect();
    let name = dice.pick(&["harian", "Harian", "bulanan"]).expect("one");
    let known = dice.pick(&known);
    let change = match (dice.roll(4), known) {
        (0, Some(it)) => data.rename_template(it, name).ok().flatten(),
        (1, Some(it)) => data.delete_template(it),
        (2, Some(it)) => {
            data.use_template(it);
            None
        }
        _ => {
            _ = data.save_task_as_template(id, name);
            None
        }
    };
    taken.extend(change.map(Said::Template));
}

fn a_message(dice: &mut Dice, data: &Workspace) -> Option<MessagePath> {
    let id = chat(dice.pick(&[GENERAL, MONEY])?);
    let messages = data.conversation(id)?.messages.iter();
    let messages: Vec<_> = messages.filter(|it| it.is_said()).map(|it| it.id).collect();
    Some(MessagePath::in_chat(id, dice.pick(&messages)?))
}

fn link(dice: &mut Dice, data: &mut Workspace, taken: &mut Vec<Said>, task: TaskId) {
    let Some(path) = a_message(dice, data) else {
        return;
    };
    let linked = data.message_at(path).and_then(|it| it.task);
    if let Some(task) = linked {
        if data.unlink_task(path.chat, path.id, task) {
            taken.push(Said::Unlink(path.chat, path.id, task));
        }
    } else if data.link_task(path.chat, path.id, task) {
        taken.push(Said::Link(path.chat, path.id, task));
    }
}

fn take_back(data: &mut Workspace, said: Said) {
    match said {
        Said::Comment(it) => _ = data.restore_comment(&it),
        Said::File(it) => _ = data.restore_file(&it),
        Said::Template(it) => _ = data.undo_setup(it),
        Said::Link(chat, message, task) => _ = data.undo_link(chat, message, task),
        Said::Unlink(chat, message, task) => data.relink_task(chat, message, task),
        Said::Message(it) => _ = data.restore_message(&it),
    }
}

// One after the other

fn talking() -> (Server, Client, Client, TaskId) {
    at(0);
    let mut server = Server::with_talk();
    let mut rani = Client::new(RANI, &server);
    let mut dewi = Client::new(DEWI, &server);
    let task = rani.act(|it| it.create_task(&draft("Hitung stok", STORE)));
    let task = task.expect("a task");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    for client in [&mut rani, &mut dewi] {
        client.look_everywhere();
        client.settle(&mut server);
    }
    (server, rani, dewi, task)
}

#[test]
fn own_words_on_a_task_that_waits_too_are_all_there_are() {
    let (.., mut dewi, _) = talking();
    dewi.act(|it| it.look_at(Vec::new()));
    let task = dewi.act(|it| it.create_task(&draft("Cari lokasi", STORE)));
    let task = task.expect("a task");
    dewi.act(|it| it.comment(task, "mulai dari Depok"));
    let task = dewi.root.task(task).expect("it");
    assert_eq!(task.comment_count(), 1);
    assert!(!task.is_missing_comments());
}

fn said(client: &Client, task: TaskId) -> Vec<String> {
    let task = client.root.task(task).expect("it is there");
    task.comments.iter().map(|it| it.body.to_string()).collect()
}

fn find(client: &Client, task: TaskId, body: &str) -> CommentId {
    let task = client.root.task(task).expect("it is there");
    let mut comments = task.comments.iter();
    comments
        .find(|it| *it.body == *body)
        .expect("it is said")
        .id
}

#[test]
fn a_comment_reaches_the_other_and_counts_where_nobody_looks() {
    let (mut server, mut rani, mut dewi, task) = talking();
    rani.act(|it| it.look_at(Vec::new()));
    for ix in 0..60 {
        dewi.act(|it| it.comment(task, &format!("baris {ix}")));
    }
    let own = dewi.root.task(task).expect("it");
    assert!(own.comments[0].is_waiting);
    assert_eq!(own.comment_count(), 60);
    meet(&mut server, [&mut dewi, &mut rani]);
    assert_eq!(rani.root.task(task).expect("it").comment_count(), 60);

    // Twenty tasks later nothing of it would be here. It opens with the end.
    let mut budi = Client::new(BUDI, &server);
    assert_eq!(said(&budi, task), Vec::<String>::new());
    assert!(budi.root.task(task).expect("it").is_missing_comments());
    budi.look_everywhere();
    budi.settle(&mut server);
    assert_eq!(said(&budi, task).len(), 50);
    assert_eq!(said(&budi, task)[0], "baris 10");
    assert_eq!(budi.root.task(task).expect("it").comment_count(), 60);
    assert!(budi.act(|it| it.load_earlier_comments(task)));
    let window = budi.root.task(task).expect("it").comment_window();
    assert!(window.expect("it is a part").is_loading);
    budi.settle(&mut server);
    assert_eq!(said(&budi, task).len(), 60);
    assert!(!budi.act(|it| it.load_earlier_comments(task)));
}

#[test]
fn a_task_that_somebody_else_reacted_on_is_not_private_where_nobody_looks() {
    let (mut server, mut rani, mut dewi, task) = talking();
    rani.act(|it| it.comment(task, "sudah"));
    meet(&mut server, [&mut rani, &mut dewi]);
    let mut other = Client::new(RANI, &server);
    other.settle(&mut server);
    assert!(other.root.can_be_private(task));

    let comment = find(&dewi, task, "sudah");
    let agree = ReactionKind::Agree;
    assert!(dewi.act(|it| it.toggle_comment_reaction(task, comment, agree)));
    meet(&mut server, [&mut dewi, &mut other]);
    assert!(other.root.task(task).expect("it").is_missing_comments());
    assert!(!other.root.can_be_private(task));
}

#[test]
fn a_comment_on_a_task_that_goes_keeps_its_words() {
    for is_deleted_first in [true, false] {
        let (mut server, mut rani, mut dewi, task) = talking();
        let deleted = rani.act(|it| it.delete_task(task)).expect("deleted");
        dewi.act(|it| it.comment(task, "tinggal rak belakang"));
        if is_deleted_first {
            rani.settle(&mut server);
            dewi.settle(&mut server);
            assert_eq!(dewi.refused[0].reason, RefusalReason::Unavailable);
            let unsent = &dewi.replica.unsent()[0];
            assert_eq!(unsent.text, "tinggal rak belakang");
            assert!(matches!(unsent.place, UnsentPlace::Comment { .. }));
        } else {
            dewi.settle(&mut server);
            rani.settle(&mut server);
            // It went with the task and comes back with it.
            rani.act(|it| it.restore_task(&deleted));
        }
        meet(&mut server, [&mut rani, &mut dewi]);
        assert_same_talk(&mut server, &mut [&mut rani, &mut dewi]);
        if !is_deleted_first {
            assert_eq!(said(&dewi, task), ["tinggal rak belakang"]);
        }
    }
}

#[test]
fn an_answer_stays_when_the_other_one_goes() {
    let (mut server, mut rani, mut dewi, task) = talking();
    rani.act(|it| it.comment(task, "kapan?"));
    meet(&mut server, [&mut rani, &mut dewi]);
    let asked = find(&dewi, task, "kapan?");
    dewi.act(|it| it.answer_comment(task, Some(asked), "besok"));
    dewi.settle(&mut server);
    let deleted = rani.act(|it| it.delete_comment(task, asked));
    rani.act(|it| it.restore_comment(&deleted.expect("her own")));
    let deleted = rani.act(|it| it.delete_comment(task, asked));
    assert!(deleted.is_some());
    meet(&mut server, [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        assert_eq!(said(client, task), ["besok"]);
        let task = client.root.task(task).expect("it");
        assert!(task.answered(asked).is_none());
        assert_eq!(task.comments[0].answers, Some(asked));
    }
}

#[test]
fn a_file_goes_before_what_needs_it_and_holds_up_nothing_else() {
    let (mut server, mut rani, mut dewi, task) = talking();
    rani.act(|it| it.attach_to_task(task, vec![new_file("foto")]));
    rani.act(|it| {
        let files = it.name_files(vec![new_file("nota")]);
        it.answer_comment_with(task, None, "", files)
    });
    rani.act(|it| it.rename_task(task, "Hitung stok rak"));
    // Not yet: the disk has not seen the files.
    rani.save_copy();
    let next = rani.replica.next_batch().expect("the title can go");
    assert!(matches!(next.commands[..], [Command::ChangeTask { .. }]));

    meet(&mut server, [&mut rani, &mut dewi]);
    let names = |client: &Client| -> Vec<String> {
        let files = client.root.files(crate::FileScope::Everywhere);
        files.iter().map(|it| it.file.name.to_string()).collect()
    };
    assert_eq!(names(&dewi).len(), 2, "{:?}", names(&dewi));

    // A copy takes the file over, and the original can lose it.
    let copy = dewi.act(|it| it.duplicate_task(task, "Salinan", false))[0];
    let file = dewi.root.task(task).expect("it").files[0].file.id;
    let removed = dewi.act(|it| it.remove_file(FilePlace::Task(task), file));
    meet(&mut server, [&mut dewi, &mut rani]);
    assert_eq!(rani.root.task(task).expect("it").files, []);
    assert_eq!(rani.root.task(copy).expect("it").files[0].file.id, file);
    dewi.act(|it| it.restore_file(&removed.expect("removed")));
    meet(&mut server, [&mut dewi, &mut rani]);
    assert_eq!(rani.root.task(task).expect("it").files.len(), 1);
    assert_same_talk(&mut server, &mut [&mut rani, &mut dewi]);
}

#[test]
fn a_comment_that_still_waits_for_its_file_can_be_taken_back() {
    let (mut server, mut rani, _, task) = talking();
    rani.act(|it| {
        let files = it.name_files(vec![new_file("nota")]);
        it.answer_comment_with(task, None, "salah kirim", files)
    });
    let id = find(&rani, task, "salah kirim");
    assert!(rani.act(|it| it.delete_comment(task, id)).is_some());
    assert_eq!(rani.replica.queue, []);
    rani.settle(&mut server);
    let wire = inupm_protocol::CommentId::new(id.0).expect("small");
    assert!(!server.knows(RecordKey::Comment { id: wire }));
}

#[test]
fn two_who_finish_a_task_get_one_next_one() {
    let (mut server, mut rani, mut dewi, task) = talking();
    rani.act(|it| it.set_task_repeat(task, Some(Repeat::Daily)));
    meet(&mut server, [&mut rani, &mut dewi]);
    for client in [&mut rani, &mut dewi] {
        client.act(|it| it.set_task_status(task, TaskStatus::Done));
        assert!(client.root.next_of(task).is_none(), "the server makes it");
    }
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(rani.root.tasks().count(), 2);
    let next = rani.root.next_of(task).expect("made").id;
    assert_eq!(
        rani.root.task(next).expect("it").repeat(),
        Some(Repeat::Daily)
    );
    // Each of them hears of it once.
    for client in [&mut rani, &mut dewi] {
        client.notice();
        let made: Vec<_> = client.root.repeats().iter().map(|it| it.next).collect();
        assert_eq!(made, [next]);
    }
    let made = rani.root.repeats()[0];
    assert!(rani.act(|it| it.undo_repeat(made)));
    meet(&mut server, [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        assert_eq!(client.root.tasks().count(), 1);
        let task = client.root.task(task).expect("it");
        assert_eq!(task.repeat(), Some(Repeat::Daily));
        assert_ne!(task.status, TaskStatus::Done);
    }
}

#[test]
fn the_history_comes_when_it_is_opened_and_again_after_a_change() {
    let (mut server, mut rani, mut dewi, task) = talking();
    dewi.act(|it| it.rename_task(task, "Hitung stok rak"));
    meet(&mut server, [&mut dewi, &mut rani]);
    let past = rani.root.past_of(task).expect("it is open");
    assert_eq!((past.count, past.is_whole), (2, true));
    let first = &past.items[0];
    assert_eq!(first.by.0, DEWI);
    assert!(
        matches!(&first.what, Past::Plain(crate::ChangeKind::Title { to, .. }) if **to == *"Hitung stok rak")
    );

    for ix in 0..70 {
        dewi.act(|it| it.rename_task(task, &format!("Nama {ix}")));
    }
    meet(&mut server, [&mut dewi, &mut rani]);
    let past = rani.root.past_of(task).expect("it is open");
    assert_eq!((past.items.len(), past.count), (50, 72));
    assert!(rani.act(|it| it.load_more_history(task)));
    rani.settle(&mut server);
    let past = rani.root.past_of(task).expect("it is open");
    assert_eq!((past.items.len(), past.is_whole), (72, true));
    // Nobody looks any more.
    rani.act(|it| it.look_at(Vec::new()));
    assert!(rani.root.past_of(task).is_none());
}

#[test]
fn two_who_make_a_template_of_one_name_and_one_that_is_used() {
    let (mut server, mut rani, mut dewi, task) = talking();
    for client in [&mut rani, &mut dewi] {
        let made = client.act(|it| it.save_task_as_template(task, "Harian"));
        assert!(made.is_ok_and(|it| it.is_some()));
    }
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(dewi.refused[0].reason, RefusalReason::Taken);
    let id = dewi.root.templates(SHOP).next().expect("one").id;
    assert_eq!(dewi.root.templates(SHOP).count(), 1);
    let made = dewi.act(|it| it.use_template(id))[0];
    meet(&mut server, [&mut dewi, &mut rani]);
    rani.look_everywhere();
    rani.settle(&mut server);
    let past = rani.root.past_of(made).expect("it is open");
    assert!(
        matches!(&past.items[0].what, Past::Plain(crate::ChangeKind::FromTemplate(it)) if **it == *"Harian")
    );
}

#[test]
fn a_message_belongs_to_whoever_was_first() {
    let (mut server, mut rani, mut dewi, task) = talking();
    let other = rani.act(|it| it.create_task(&draft("Cat rak", STORE)));
    let other = other.expect("a task");
    let general = chat(GENERAL);
    let sent = rani.act(|it| it.post(general, "rak kotor"));
    let message = sent.expect("sent");
    meet(&mut server, [&mut rani, &mut dewi]);
    assert!(rani.act(|it| it.link_task(general, message, task)));
    assert!(dewi.act(|it| it.link_task(general, message, other)));
    meet(&mut server, [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        let message = client.root.message(general, message).expect("it");
        assert_eq!(message.task, Some(task));
    }
    assert_same_talk(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.root.talk_about(task).expect("open").count, 1);
    // An undo that comes too late takes nothing away.
    assert!(!dewi.act(|it| it.undo_link(general, message, other)));
}

#[test]
fn a_shared_task_out_of_sight_says_nothing_of_itself() {
    let (mut server, mut rani, mut dewi, task) = talking();
    let to = Destination::Conversation(chat(GENERAL));
    rani.act(|it| it.share_task(task, to, "")).expect("shared");
    // Nobody shares what only they see.
    let own = rani.act(|it| it.create_task(&draft("Rahasia", OWN)));
    assert!(
        rani.act(|it| it.share_task(own.expect("a task"), to, ""))
            .is_none()
    );
    meet(&mut server, [&mut rani, &mut dewi]);
    let shown = |client: &Client| {
        let mut messages = client.chat(GENERAL).messages.iter();
        let message = messages.rfind(|it| it.brings_card());
        message.expect("it is there").clone()
    };
    assert_eq!(shown(&dewi).task, Some(task));
    server.limit_to_general(BUDI);
    let mut budi = Client::new(BUDI, &server);
    budi.settle(&mut server);
    let message = shown(&budi);
    assert_eq!(message.task, None);
    assert!(message.shared.expect("a card").is_unseen());
    assert!(!format!("{:?}", budi.replica.base).contains("Hitung stok"));
}
