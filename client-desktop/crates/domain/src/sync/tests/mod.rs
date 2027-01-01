mod asked;
mod attack;
mod client;
mod cost;
mod docs;
mod files;
mod goals;
mod inbox;
mod leftovers;
mod own;
mod rules;
mod server;
mod talk;
mod walk;
mod wishes;
mod work;

use std::sync::Arc;

use inupm_protocol as wire;
use wire::{Command, RecordKey, RefusalReason, Seq, TaskField, Timestamp};

use super::{Mismatch, Progress, UnsentPlace};
use crate::{
    Access, ChatLine, Delivery, Due, Group, MemberId, MessagePath, Moment, Placement, Priority,
    ProjectId, StageId, TaskDraft, TaskId, TaskStatus, Workspace, clock::still, mock,
};
use client::{Client, Request, chat};
use server::{BUDI, COMPANY, DEWI, GENERAL, LUNCH, MONEY, OWN, RANI, STORE, Server};

/// 5 January 2027, 09:00 in Jakarta.
const MORNING: i64 = 1_799_114_400_000;

/// Sets the time of the computer.
fn at(minute: i64) {
    let now = MORNING + minute * 60_000;
    still::TIME.set(Some(Timestamp::from_unix_millis(now)));
}

fn draft(title: &str, project: u64) -> TaskDraft {
    TaskDraft {
        title: title.into(),
        ..TaskDraft::blank(ProjectId(project), MemberId(RANI))
    }
}

fn path(client: &Client, id: u64, body: &str) -> MessagePath {
    MessagePath {
        chat: chat(id),
        parent: None,
        id: client.find(id, body),
    }
}

impl Client {
    fn say(&mut self, to: u64, body: &str) {
        self.act(|it| it.post(chat(to), body)).expect("a message");
    }

    fn plan(&mut self, title: &str) -> TaskId {
        let task = self.act(|it| it.create_task(&draft(title, STORE)));
        task.expect("a task")
    }

    /// Every command that waits, in one list.
    fn waiting(&self) -> Vec<Command> {
        let entries = self.replica.queue.iter();
        entries.flat_map(|it| it.batch.commands.clone()).collect()
    }
}

fn company() -> (Server, Client, Client) {
    at(0);
    let mut server = Server::new();
    let mut rani = Client::new(RANI, &server);
    let mut dewi = Client::new(DEWI, &server);
    rani.settle(&mut server);
    dewi.settle(&mut server);
    (server, rani, dewi)
}

/// Both hold the same as someone who comes with nothing.
fn assert_converged(server: &Server, clients: &[&Client]) {
    for client in clients {
        let fresh = Client::new(client.me, server);
        let (own, wanted) = (client.picture(), fresh.picture());
        for (own, wanted) in own.lines().zip(wanted.lines()) {
            assert_eq!(own, wanted, "for member {}", client.me);
        }
        assert_eq!(own.len(), wanted.len());
    }
}

// Point 2

#[test]
fn two_people_write_at_once_and_see_the_same() {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.plan("Hitung stok");
    rani.settle(&mut server);
    dewi.settle(&mut server);

    rani.say(GENERAL, "dari Rani");
    dewi.say(GENERAL, "dari Dewi");
    rani.act(|it| it.rename_task(task, "Hitung stok akhir"));
    dewi.act(|it| it.set_task_priority(task, Priority::Urgent));
    rani.act(|it| it.describe_task(task, "Rak A"));
    dewi.act(|it| it.describe_task(task, "Rak B"));
    let due = Some(Due::at(Moment::new(200, 14, 30)));
    dewi.act(|it| it.set_task_due(task, due));

    dewi.settle(&mut server);
    rani.settle(&mut server);
    dewi.settle(&mut server);

    assert_eq!(server.texts(GENERAL), ["dari Dewi", "dari Rani"]);
    assert_eq!(rani.texts(GENERAL), server.texts(GENERAL));
    let shown = dewi.root.task(task).expect("it is there");
    assert_eq!(&*shown.title, "Hitung stok akhir");
    assert_eq!(&*shown.description, "Rak A");
    assert_eq!((shown.priority, shown.due), (Priority::Urgent, due));
    assert_converged(&server, &[&rani, &dewi]);
}

#[test]
fn two_people_move_tasks_at_once() {
    let (mut server, mut rani, mut dewi) = company();
    for title in ["e", "d", "c", "b", "a"] {
        rani.plan(title);
    }
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(dewi.titles(), ["a", "b", "c", "d", "e"]);

    let open = Group::Status(TaskStatus::NotStarted);
    let (a, c, e) = (rani.task("a"), rani.task("c"), rani.task("e"));
    rani.act(|it| it.move_task(e, open, Placement::Before(a)));
    dewi.act(|it| it.move_task(a, open, Placement::After(c)));
    assert_eq!(rani.waiting().len(), 1);
    assert_eq!(dewi.waiting().len(), 1);

    rani.settle(&mut server);
    dewi.settle(&mut server);
    rani.settle(&mut server);
    assert_eq!(server.titles(), ["e", "b", "c", "a", "d"]);
    assert_eq!(rani.titles(), server.titles());
    assert_eq!(dewi.titles(), server.titles());
}

#[test]
fn ranks_without_room_are_spread_out_for_everyone() {
    let (mut server, mut rani, mut dewi) = company();
    let open = Group::Status(TaskStatus::NotStarted);
    let last = rani.plan("last");
    let mut first = rani.plan("first");
    for ix in 0..40 {
        let new = rani.plan(&format!("task {ix}"));
        // Always into the same half of what is left.
        rani.act(|it| it.move_task(new, open, Placement::Before(last)));
        first = new;
        rani.settle(&mut server);
    }
    dewi.settle(&mut server);
    assert_eq!(rani.titles(), server.titles());
    assert_eq!(dewi.titles(), server.titles());
    assert_eq!(rani.root.task_order.iter().rev().nth(1), Some(&first));
}

// Point 4

#[test]
fn whoever_is_taken_out_sees_nothing_and_whoever_returns_sees_all() {
    let (mut server, mut rani, mut dewi) = company();
    rani.say(MONEY, "satu");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(dewi.texts(MONEY), ["satu"]);

    let dewi_id = MemberId(DEWI);
    rani.act(|it| it.remove_person(chat(MONEY), dewi_id));
    rani.say(MONEY, "rahasia");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert!(dewi.root.conversation(chat(MONEY)).is_none());
    let file = String::from_utf8(dewi.disk.0.clone().expect("a file")).expect("text");
    assert!(!file.contains("satu") && !file.contains("rahasia"));

    rani.act(|it| it.add_people(chat(MONEY), &[dewi_id]));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(dewi.texts(MONEY), ["satu", "rahasia"]);
    // What was said before is no news.
    assert_eq!(dewi.chat(MONEY).first_unread, None);
    assert_converged(&server, &[&rani, &dewi]);
}

#[test]
fn access_that_came_and_went_while_away_brings_everything() {
    let (mut server, mut rani, mut dewi) = company();
    dewi.cut();
    rani.say(MONEY, "satu");
    let dewi_id = MemberId(DEWI);
    rani.act(|it| it.remove_person(chat(MONEY), dewi_id));
    rani.say(MONEY, "dua");
    rani.act(|it| it.add_people(chat(MONEY), &[dewi_id]));
    rani.say(MONEY, "tiga");
    rani.settle(&mut server);

    dewi.settle(&mut server);
    assert_eq!(dewi.texts(MONEY), ["satu", "dua", "tiga"]);
    let first = dewi.chat(MONEY).first_unread;
    assert_eq!(first, Some(dewi.find(MONEY, "tiga")));
    assert_converged(&server, &[&rani, &dewi]);
}

#[test]
fn what_was_written_into_a_lost_channel_is_kept_as_text() {
    let (mut server, mut rani, mut dewi) = company();
    dewi.cut();
    dewi.say(MONEY, "laporan panjang");
    rani.act(|it| it.remove_person(chat(MONEY), MemberId(DEWI)));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert!(dewi.root.conversation(chat(MONEY)).is_none());
    assert_eq!(dewi.replica.unsent()[0].text, "laporan panjang");
    assert_eq!(server.texts(MONEY), Vec::<String>::new());
}

// Point 6

#[test]
fn a_change_is_sent_once_however_often_the_screen_says_so() {
    let (mut server, mut rani, _) = company();
    let before = server.commands_seen();
    rani.say(GENERAL, "halo");
    let task = rani.plan("Hitung stok");
    rani.notice();
    rani.act(|it| it.set_task_priority(task, Priority::High));
    rani.notice();
    rani.save();
    assert!(rani.send());
    rani.notice();
    assert_eq!(rani.replica.waiting(), 3);
    rani.settle(&mut server);
    rani.notice();
    assert_eq!(rani.replica.waiting(), 0);
    assert_eq!(server.commands_seen() - before, 3);
}

#[test]
fn work_without_a_connection_survives_a_restart() {
    let (mut server, mut rani, mut dewi) = company();
    rani.cut();
    rani.say(GENERAL, "satu");
    let task = rani.plan("Hitung stok");
    rani.act(|it| it.set_task_priority(task, Priority::High));
    rani.save();
    let before = rani.picture();
    rani.restart();
    assert_eq!(rani.picture(), before);
    let sending = &rani.chat(GENERAL).messages[0];
    assert_eq!(sending.delivery, Delivery::Sending);
    rani.say(GENERAL, "dua");
    rani.save();

    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(server.texts(GENERAL), ["satu", "dua"]);
    assert_eq!(server.titles(), ["Hitung stok"]);
    assert_eq!(rani.chat(GENERAL).messages[0].delivery, Delivery::Sent);
    assert_converged(&server, &[&rani, &dewi]);
}

/// The same work with an end of the application at every place between two
/// steps. What was on the disk arrives, and arrives once.
#[test]
fn an_end_between_any_two_steps_loses_and_doubles_nothing() {
    for end in 0..18 {
        let (mut server, mut rani, _) = company();
        let mut step = 0;
        let mut may_end = |rani: &mut Client| {
            if step == end {
                rani.restart();
                rani.connect(&server);
            }
            step += 1;
        };
        rani.act(|it| it.post(chat(GENERAL), "satu"));
        rani.save_copy();
        may_end(&mut rani);
        rani.save_workspace();
        may_end(&mut rani);
        rani.act(|it| it.create_task(&draft("Hitung stok", STORE)));
        rani.save_copy();
        may_end(&mut rani);
        rani.save_workspace();
        may_end(&mut rani);
        for _ in 0..3 {
            rani.send();
            if step == end {
                rani.restart();
                rani.connect(&server);
            }
            step += 1;
            rani.reach(&mut server);
            if step == end {
                rani.restart();
                rani.connect(&server);
            }
            step += 1;
            rani.hear();
            rani.save_copy();
            if step == end {
                rani.restart();
                rani.connect(&server);
            }
            step += 1;
            rani.stream(&server);
            rani.receive();
            if step == end {
                rani.restart();
                rani.connect(&server);
            }
            step += 1;
        }
        rani.settle(&mut server);
        assert_eq!(server.texts(GENERAL), ["satu"], "end at {end}");
        assert_eq!(server.titles(), ["Hitung stok"], "end at {end}");
        assert_converged(&server, &[&rani]);
    }
}

#[test]
fn nothing_leaves_before_it_is_on_the_disk() {
    let (_, mut rani, _) = company();
    rani.say(GENERAL, "halo");
    assert!(rani.replica.is_save_urgent());
    assert_eq!(rani.replica.next_batch(), None);
    let old = rani.replica.revision() - 1;
    rani.replica.saved(old);
    assert_eq!(rani.replica.next_batch(), None);
    rani.save_copy();
    assert!(!rani.replica.is_save_urgent());
    assert!(rani.replica.next_batch().is_some());
}

#[test]
fn a_delivery_does_not_take_what_was_just_changed() {
    let (mut server, mut rani, mut dewi) = company();
    dewi.say(GENERAL, "dari Dewi");
    dewi.settle(&mut server);
    rani.stream(&server);
    // Nobody told the copy yet.
    rani.root.post(chat(GENERAL), "dari Rani");
    assert!(rani.receive());
    assert_eq!(rani.texts(GENERAL), ["dari Dewi", "dari Rani"]);
    rani.settle(&mut server);
    assert_eq!(server.texts(GENERAL), ["dari Dewi", "dari Rani"]);
}

#[test]
fn an_answer_does_not_move_the_cursor() {
    let (mut server, mut rani, mut dewi) = company();
    dewi.say(GENERAL, "dari Dewi");
    dewi.settle(&mut server);
    rani.say(GENERAL, "dari Rani");
    rani.save();
    rani.send();
    rani.reach(&mut server);
    let cursor = rani.replica.cursor;
    rani.hear();
    assert_eq!(rani.replica.cursor, cursor);
    // It stays on the screen until the delivery with it comes.
    assert_eq!(rani.texts(GENERAL), ["dari Rani"]);
    assert!(matches!(
        rani.replica.queue[0].progress,
        Progress::Accepted { .. }
    ));
    rani.stream(&server);
    rani.receive();
    assert_eq!(rani.replica.waiting(), 0);
    assert_eq!(rani.texts(GENERAL), ["dari Dewi", "dari Rani"]);
}

// Point 7

#[test]
fn a_refusal_takes_along_what_depends_on_it_and_keeps_the_words() {
    let (mut server, mut rani, _) = company();
    let old = rani.plan("Lama");
    rani.plan("Atas");
    rani.settle(&mut server);
    rani.cut();
    let own = rani.act(|it| it.create_task(&draft("Belanja", OWN)));
    let own = own.expect("a task");
    rani.act(|it| it.rename_task(own, "Belanja besok"));
    // Stands below a task that never comes to be.
    let open = Group::Status(TaskStatus::NotStarted);
    rani.act(|it| it.move_task(old, open, Placement::After(own)));
    rani.say(GENERAL, "tetap terkirim");
    server.archive_project(OWN, true);

    rani.settle(&mut server);
    assert_eq!(rani.refused.len(), 1);
    let refused = &rani.refused[0];
    assert_eq!(refused.reason, RefusalReason::Unavailable);
    assert_eq!(refused.batches.len(), 2);
    assert!(refused.is_worth_telling());
    let unsent = rani.replica.unsent();
    let texts: Vec<_> = unsent.iter().map(|it| &*it.text).collect();
    assert_eq!(texts, ["Belanja", "Belanja besok"]);
    assert!(matches!(unsent[0].place, UnsentPlace::NewTask { .. }));
    assert_eq!(server.texts(GENERAL), ["tetap terkirim"]);
    assert_eq!(server.titles(), ["Lama", "Atas"]);
    assert_eq!(rani.titles(), server.titles());
    assert_converged(&server, &[&rani]);

    rani.restart();
    assert_eq!(rani.replica.unsent().len(), 2);
    assert_eq!(rani.replica.take_unsent(0).expect("it").text, "Belanja");
    assert!(!rani.replica.is_saved());
    assert_eq!(rani.replica.unsent().len(), 1);
}

#[test]
fn a_task_below_a_refused_one_stands_where_that_would_have_stood() {
    let (mut server, mut rani, _) = company();
    let top = rani.plan("atas");
    rani.settle(&mut server);
    rani.cut();
    let open = Group::Status(TaskStatus::NotStarted);
    let mut above = top;
    for (title, project) in [("a", OWN), ("b", OWN), ("c", STORE)] {
        rani.act(|it| {
            let new = it.create_task(&draft(title, project)).expect("a task");
            it.move_task(new, open, Placement::After(above));
            above = new;
        });
    }
    assert_eq!(rani.titles(), ["atas", "a", "b", "c"]);
    server.archive_project(OWN, true);
    rani.settle(&mut server);
    assert_eq!(server.titles(), ["atas", "c"]);
    assert_eq!(rani.refused.len(), 2);
}

#[test]
fn a_refused_value_goes_back_to_that_of_the_server() {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.plan("Hitung stok");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    dewi.cut();
    rani.act(|it| it.delete_task(task));
    rani.settle(&mut server);
    dewi.act(|it| it.rename_task(task, "Hitung semua"));
    assert_eq!(dewi.titles(), ["Hitung semua"]);
    dewi.settle(&mut server);
    assert_eq!(dewi.titles(), Vec::<String>::new());
    assert_eq!(dewi.replica.unsent()[0].text, "Hitung semua");
}

#[test]
fn a_batch_nobody_can_read_does_not_block_the_others() {
    let (mut server, mut rani, _) = company();
    rani.say(GENERAL, "satu");
    rani.say(GENERAL, "dua");
    rani.save();
    let id = rani.replica.next_batch().expect("it waits").id;
    let step = rani.replica.answer_unreadable(&mut rani.root, id);
    assert_eq!(step.refused.len(), 1);
    rani.settle(&mut server);
    assert_eq!(server.texts(GENERAL), ["dua"]);
    assert_eq!(rani.replica.unsent()[0].text, "satu");
}

// Point 8

#[test]
fn taking_back_does_not_undo_what_someone_else_decided_since() {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.plan("Hitung stok");
    rani.settle(&mut server);
    dewi.settle(&mut server);

    rani.act(|it| it.set_task_priority(task, Priority::Urgent));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    dewi.act(|it| it.set_task_priority(task, Priority::High));
    dewi.settle(&mut server);
    // The news did not reach Rani yet.
    rani.act(|it| it.set_task_priority(task, Priority::Normal));
    let waiting = rani.waiting();
    let Some(Command::ChangeTask { only_if, .. }) = waiting.first() else {
        panic!("{waiting:?}");
    };
    let value = wire::Priority::Urgent;
    assert_eq!(*only_if, Some(TaskField::Priority { value }));

    rani.settle(&mut server);
    let known = server.task(task.0).expect("it is there");
    assert_eq!(known.priority, wire::Priority::High);
    let shown = rani.root.task(task).expect("it is there");
    assert_eq!(shown.priority, Priority::High);
}

#[test]
fn a_new_decision_after_the_news_counts() {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.plan("Hitung stok");
    rani.act(|it| it.set_task_priority(task, Priority::Urgent));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    dewi.act(|it| it.set_task_priority(task, Priority::High));
    dewi.settle(&mut server);
    rani.settle(&mut server);
    rani.act(|it| it.set_task_priority(task, Priority::Normal));
    assert!(matches!(
        rani.waiting()[..],
        [Command::ChangeTask { only_if: None, .. }]
    ));
}

#[test]
fn a_deleted_task_returns_with_what_others_did_to_it() {
    let (mut server, mut rani, mut dewi) = company();
    let below = rani.plan("bawah");
    let task = rani.plan("tengah");
    rani.plan("atas");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    dewi.act(|it| it.rename_task(task, "dari Dewi"));
    dewi.settle(&mut server);

    let deleted = rani.act(|it| it.delete_task(task)).expect("a task");
    rani.settle(&mut server);
    assert_eq!(rani.titles(), ["atas", "bawah"]);
    let open = Group::Status(TaskStatus::NotStarted);
    rani.act(|it| it.move_task(below, open, Placement::Last));
    rani.act(|it| it.restore_task(&deleted));
    assert!(matches!(rani.waiting()[..], [Command::RestoreTask { .. }]));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(rani.titles(), ["atas", "dari Dewi", "bawah"]);
    assert_converged(&server, &[&rani, &dewi]);
}

#[test]
fn a_deleted_message_returns_to_its_place() {
    let (mut server, mut rani, mut dewi) = company();
    for body in ["satu", "dua", "tiga"] {
        rani.say(GENERAL, body);
    }
    let two = path(&rani, GENERAL, "dua");
    rani.settle(&mut server);
    let deleted = rani.act(|it| it.delete_message(two)).expect("a message");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(dewi.texts(GENERAL), ["satu", "tiga"]);
    rani.restart();
    rani.act(|it| it.restore_message(&deleted));
    assert_eq!(rani.texts(GENERAL), ["satu", "dua", "tiga"]);
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(dewi.texts(GENERAL), ["satu", "dua", "tiga"]);
    assert_converged(&server, &[&rani, &dewi]);
}

#[test]
fn a_member_taken_out_by_someone_else_stays_out() {
    let (mut server, mut rani, mut dewi) = company();
    let budi = MemberId(BUDI);
    let general = chat(GENERAL);
    // Dewi manages it as well, so she may take people out.
    let added = rani.act(|it| {
        it.remove_person(general, budi);
        it.add_people(general, &[budi]).expect("a change")
    });
    rani.settle(&mut server);
    dewi.settle(&mut server);

    let lunch = chat(LUNCH);
    let joined = rani.act(|it| it.join_channel(lunch)).expect("a change");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    dewi.act(|it| it.remove_person(lunch, MemberId(RANI)));
    dewi.settle(&mut server);
    rani.settle(&mut server);
    dewi.act(|it| it.add_people(lunch, &[MemberId(RANI)]));
    dewi.settle(&mut server);
    rani.settle(&mut server);
    // Rani is in again, but not because she joined.
    rani.act(|it| it.undo_chat_change(&joined));
    assert_eq!(rani.waiting(), []);
    assert!(rani.chat(LUNCH).members.contains(&MemberId(RANI)));

    rani.act(|it| it.undo_chat_change(&added));
    rani.settle(&mut server);
    assert_eq!(server.members(GENERAL), [RANI, DEWI]);
}

// Point 9

#[test]
fn another_history_reloads_and_keeps_the_queue() {
    let (mut server, mut rani, mut dewi) = company();
    rani.say(GENERAL, "satu");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    let backup = server.clone();
    dewi.say(GENERAL, "terlupa");
    dewi.settle(&mut server);
    rani.say(GENERAL, "dua");
    rani.save();
    rani.send();
    rani.reach(&mut server);
    rani.hear();
    assert!(matches!(
        rani.replica.queue[0].progress,
        Progress::Accepted { .. }
    ));
    rani.cut();
    rani.say(GENERAL, "tiga");

    server = backup;
    server.epoch = wire::Epoch::from_bytes([2; 16]);
    rani.settle(&mut server);
    dewi.cut();
    dewi.settle(&mut server);
    assert_eq!(server.texts(GENERAL), ["satu", "dua", "tiga"]);
    assert_converged(&server, &[&rani, &dewi]);
}

#[test]
fn a_cursor_ahead_of_the_server_reloads() {
    let (mut server, mut rani, _) = company();
    let backup = server.clone();
    rani.say(GENERAL, "satu");
    rani.settle(&mut server);
    assert_eq!(rani.replica.cursor, Seq(1));
    rani.cut();
    server = backup;
    rani.say(GENERAL, "dua");
    rani.settle(&mut server);
    assert_eq!(server.texts(GENERAL), ["dua"]);
    assert_converged(&server, &[&rani]);
}

#[test]
fn an_answer_or_a_delivery_that_does_not_fit_changes_nothing() {
    let (mut server, mut rani, mut dewi) = company();
    dewi.say(GENERAL, "satu");
    dewi.settle(&mut server);
    dewi.say(GENERAL, "dua");
    dewi.settle(&mut server);
    let before = rani.picture();
    let late = server.deliver(RANI, Seq(1));
    let gap = rani.replica.deliver(&mut rani.root, late);
    assert_eq!(gap, Err(Mismatch::Gap));
    rani.say(GENERAL, "tiga");
    rani.save();
    rani.send();
    rani.reach(&mut server);
    let Some(Request::Answered(mut answer)) = rani.request.clone() else {
        panic!("no answer");
    };
    answer.epoch = wire::Epoch::from_bytes([9; 16]);
    let other = rani.replica.answer(&mut rani.root, &answer);
    assert_eq!(other, Err(Mismatch::OtherHistory));
    assert_eq!(rani.replica.waiting(), 1);
    assert_ne!(rani.picture(), before);
}

#[test]
fn records_of_another_version_wait_for_a_snapshot_and_keep_the_queue() {
    let (mut server, mut rani, _) = company();
    rani.say(GENERAL, "satu");
    rani.save();
    let file = String::from_utf8(rani.disk.0.clone().expect("a file")).expect("text");
    let this = format!("\"records\":{}", wire::RECORDS);
    assert!(file.contains(&this));
    // Also if the records themselves make no sense any more.
    let file = file.replace(&this, "\"records\":999");
    let file = file.replace(
        "\"utc_offset_minutes\":420",
        "\"utc_offset_minutes\":\"WIB\"",
    );
    rani.disk.0 = Some(file.into_bytes());
    rani.restart();
    assert!(rani.replica.needs_snapshot() && !rani.replica.has_content());
    assert_eq!(rani.replica.start(), None);
    rani.settle(&mut server);
    assert_eq!(server.texts(GENERAL), ["satu"]);
    assert_converged(&server, &[&rani]);
}

// Point 10

#[test]
fn ids_of_the_server_fit_and_the_file_opens_again() {
    let (mut server, mut rani, _) = company();
    let most = wire::ContentId::LIMIT - 1;
    let message = wire::Message::new(
        wire::MessageId::new(most).expect("the last one"),
        server::conversation(GENERAL),
        wire::Position(5),
        server::member(DEWI),
        Timestamp::from_unix_millis(MORNING),
        wire::MessageContent::Text {
            body: "paling akhir".into(),
            is_edited: false,
        },
    );
    server.put(wire::Record::Message(message));
    rani.settle(&mut server);
    let task = rani.plan("Hitung stok");
    assert!(task.0 > 1 << 32 && task.0 < wire::ContentId::LIMIT);
    rani.settle(&mut server);
    assert!(rani.root.is_on_server());
    assert_eq!(rani.root.id.0, COMPANY);

    // The workspace file alone holds all of it.
    let before = rani.picture();
    rani.replica = super::Replica::read(rani.disk.0.as_ref().expect("a file")).expect("good");
    rani.restart();
    assert_eq!(rani.picture(), before);
    // And the clock goes on in the time of the server.
    let now = rani.root.now();
    assert_eq!(now, Moment::of(Timestamp::from_unix_millis(MORNING), 420));
    assert_eq!((now.hour(), now.minute()), (9, 0));
}

#[test]
fn everything_new_gets_an_id_that_no_other_device_makes() {
    let (_, mut rani, mut dewi) = company();
    let first = rani.plan("a");
    let second = dewi.plan("a");
    assert_ne!(first, second);
    let root = &mut rani.root;
    let limit = wire::ContentId::LIMIT;
    let ids = [
        root.next_message_id().0,
        root.next_task_id().0,
        root.next_conversation().0,
        root.mint_id().expect("it has a copy"),
    ];
    assert!(ids.iter().all(|id| (1 << 32..limit).contains(id)));
    assert!(ids.is_sorted());
    let project = root.mint_project().expect("it has a copy");
    assert!(project.0 < wire::ProjectId::LIMIT);
    // The stages of a project count in tens.
    assert!(project.0 * 10 + 9 < 1 << 56);
}

#[test]
fn a_new_local_workspace_never_gets_the_id_of_a_server() {
    let (_, rani, _) = company();
    let next = rani.root.next_workspace();
    assert_eq!(next, mock::workspace().next_workspace());
    assert!(!next.is_on_server());
}

#[test]
fn no_member_of_a_server_is_a_robot() {
    let last = MemberId(wire::MemberId::LIMIT - 1);
    let mut data = mock::workspace();
    assert!(last.robot().is_none());
    data.me = last;
    assert!(data.member(last).is_none());
}

#[test]
fn derived_and_foreign_things_are_put_back_and_never_sent() {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.plan("Hitung stok");
    dewi.say(GENERAL, "dari Dewi");
    dewi.settle(&mut server);
    rani.settle(&mut server);
    let before = rani.picture();
    rani.act(|it| {
        let shown = it.tasks.get_mut(task).expect("it is there");
        shown.number = 99;
        shown.key = "XX-99".into();
        shown.status = TaskStatus::Done;
        it.name = "Lain".into();
        it.projects[0].name = "Lain".into();
        it.members[1].access = Access::Owner;
        let chat = it.conversation_mut(chat(GENERAL)).expect("it is there");
        chat.name = "lain".into();
        chat.is_private = true;
        chat.managers.clear();
        chat.messages[0].body = "kata orang lain".into();
        chat.messages[0].at = Moment::new(1, 1, 1);
        it.setup.stages.items.clear();
    });
    assert_eq!(rani.waiting(), []);
    assert_eq!(rani.picture(), before);
    // What no server would pass on must not look as if others see it.
    rani.act(|it| {
        let shown = it.tasks.get_mut(task).expect("it is there");
        shown.helpers.push(MemberId(DEWI));
        shown.repeat = Some(crate::Repeat::Daily);
    });
    assert_eq!(rani.waiting(), []);
    assert_eq!(rani.picture(), before);
    rani.act(|it| it.conversations[0].messages.clear());
    assert_eq!(rani.waiting(), []);
    assert_eq!(rani.picture(), before);
}

// Point 11

#[test]
fn whatever_takes_the_place_of_a_workspace_sends_nothing() {
    let (mut server, mut rani, _) = company();
    rani.say(GENERAL, "satu");
    rani.plan("Hitung stok");
    rani.settle(&mut server);
    let sent = server.commands_seen();
    let old = rani.root.clone();

    // Another workspace is open. This one still takes what comes.
    let sample = rani.root.parked[0].id;
    assert!(rani.root.switch_workspace(sample));
    rani.notice();
    rani.root.post(chat(GENERAL), "di contoh");
    rani.notice();
    assert_eq!(rani.replica.waiting(), 0);
    assert!(rani.replica.is_attached(&rani.root));
    assert!(rani.root.switch_workspace(crate::WorkspaceId(COMPANY)));
    rani.notice();

    // Someone reads the sample data, or a file, which is empty here.
    rani.root = mock::workspace();
    rani.notice();
    assert_eq!(rani.replica.waiting(), 0);
    assert!(!rani.replica.is_attached(&rani.root));

    // Even a copy of the right one from before does not count.
    rani.show();
    rani.root = old;
    rani.root.tasks.clear();
    rani.root.post(chat(GENERAL), "dari salinan");
    let step = rani.replica.notice(&mut rani.root);
    assert_eq!(step, super::Step::default());
    assert_eq!(rani.replica.waiting(), 0);

    rani.show();
    assert_eq!(rani.texts(GENERAL), ["satu"]);
    rani.settle(&mut server);
    assert_eq!(server.commands_seen(), sent);
}

#[test]
fn a_change_right_before_a_switch_still_counts() {
    let (mut server, mut rani, _) = company();
    let sample = rani.root.parked[0].id;
    rani.root.post(chat(GENERAL), "sambil pergi");
    assert!(rani.root.switch_workspace(sample));
    rani.notice();
    rani.settle(&mut server);
    assert_eq!(server.texts(GENERAL), ["sambil pergi"]);
}

// What nobody does here by themselves

#[test]
fn nothing_happens_by_itself_in_a_workspace_on_a_server() {
    let (mut server, mut rani, _) = company();
    let task = rani.plan("Hitung stok");
    rani.act(|it| it.set_task_due(task, Some(Due::on(10))));
    rani.act(|it| it.set_task_owner(task, MemberId(DEWI)));
    let done = StageId(STORE * 10 + 4);
    rani.act(|it| it.set_task_stage(task, done));
    rani.settle(&mut server);
    at(60 * 24 * 3);
    assert!(!rani.root.note_due());
    assert_eq!(rani.root.send_due(), []);
    assert_eq!(rani.root.next_send(), None);
    assert!(!rani.root.has_rules_to_run());
    rani.root.run_rules();
    assert!(!rani.root.has_cue());
    let before = rani.picture();
    rani.notice();
    assert_eq!(rani.replica.waiting(), 0);
    assert_eq!(rani.picture(), before);
}

#[test]
fn new_messages_of_others_are_unread_until_they_are_seen() {
    let (mut server, mut rani, mut dewi) = company();
    dewi.say(GENERAL, "satu");
    dewi.say(GENERAL, "dua");
    dewi.settle(&mut server);
    assert_eq!(dewi.chat(GENERAL).first_unread, None);
    rani.settle(&mut server);
    let one = rani.find(GENERAL, "satu");
    assert_eq!(rani.chat(GENERAL).first_unread, Some(one));

    rani.act(|it| it.mark_read(chat(GENERAL)));
    assert!(matches!(
        rani.waiting()[..],
        [Command::MarkRead { seen, .. }] if seen == wire::Position(2)
    ));
    rani.settle(&mut server);
    assert_eq!(rani.chat(GENERAL).first_unread, None);
    // Another computer of hers knows it too.
    assert_eq!(Client::new(RANI, &server).chat(GENERAL).first_unread, None);

    // Whoever looks at the conversation has read what comes in.
    dewi.say(GENERAL, "tiga");
    dewi.settle(&mut server);
    rani.stream(&server);
    rani.receive();
    assert!(rani.act(Workspace::see_fresh));
    assert_eq!(rani.chat(GENERAL).first_unread, None);
    assert_eq!(rani.replica.waiting(), 1);
}

#[test]
fn lines_about_a_channel_come_from_the_server() {
    let (mut server, mut rani, _) = company();
    rani.act(|it| it.join_channel(chat(LUNCH)));
    let lines = |client: &Client| {
        let messages = client.chat(LUNCH).messages.iter();
        let lines = messages.filter_map(|it| it.event.clone());
        lines.collect::<Vec<_>>()
    };
    assert_eq!(lines(&rani), []);
    rani.settle(&mut server);
    assert_eq!(lines(&rani), [Arc::new(ChatLine::Joined)]);
    let known = |id| server.knows(RecordKey::Message { id });
    let line = rani.chat(LUNCH).messages[0].id;
    assert!(known(wire::MessageId::new(line.0).expect("an ID")));
}

#[test]
fn a_name_from_the_server_arrives() {
    let (mut server, mut rani, _) = company();
    server.rename_channel(GENERAL, "semua");
    rani.settle(&mut server);
    assert_eq!(&*rani.chat(GENERAL).name, "semua");
}

#[test]
fn another_member_on_the_same_computer_starts_with_nothing() {
    let (server, mut rani, _) = company();
    rani.act(|it| it.set_my_status("sibuk", None));
    let dewi = Client::new(DEWI, &server);
    assert!(rani.root.open_shared(&dewi.replica));
    assert_eq!(rani.root.me, MemberId(DEWI));
    assert_eq!(rani.root.tasks.len(), 0);
    let company = crate::WorkspaceId(COMPANY);
    let all = std::iter::once(&rani.root).chain(&rani.root.parked);
    assert_eq!(all.filter(|it| it.id == company).count(), 1);
}
