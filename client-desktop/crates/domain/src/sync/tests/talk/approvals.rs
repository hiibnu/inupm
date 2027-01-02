//! Sections 85 to 88 of the contract: requests that only whoever asked and the
//! approvers can read.

use inupm_protocol::{Command, InboxReason, LeaveType, RefusalReason, limits};

use super::{device::Device, oracle, server::Server};
use crate::{
    Amount, ApprovalDraft, ApprovalId, ApprovalKind, ApprovalState, Capability, ChannelDraft,
    ConversationId, MemberId, Message, MessagePath, SetupChange, sync::UnsentPlace,
};

const RANI: u64 = 1;
const DEWI: u64 = 2;
const BUDI: u64 = 3;
const SARI: u64 = 4;
const TITLE: &str = "Kasbon-Oktober";
const NOTE: &str = "Untuk-sekolah-anak";

struct Team {
    server: Server,
    /// Asks. She owns the workspace.
    rani: Device,
    dewi: Device,
    budi: Device,
    /// In the channel, and nobody asks her.
    sari: Device,
    /// The second computer of Dewi.
    tablet: Device,
    chat: ConversationId,
}

impl Team {
    fn new() -> Self {
        let names = [
            (RANI, "Rani"),
            (DEWI, "Dewi"),
            (BUDI, "Budi"),
            (SARI, "Sari"),
        ];
        let mut server = Server::new(&names, 10);
        let mut rani = Device::new(RANI, 1, &server);
        let draft = ChannelDraft {
            name: "toko".into(),
            members: vec![MemberId(DEWI), MemberId(BUDI), MemberId(SARI)],
            ..ChannelDraft::default()
        };
        let chat = rani.act(|it| it.create_channel(&draft).expect("a free name"));
        rani.settle(&mut server);
        let mut team = Self {
            dewi: Device::new(DEWI, 2, &server),
            budi: Device::new(BUDI, 3, &server),
            sari: Device::new(SARI, 4, &server),
            tablet: Device::new(DEWI, 5, &server),
            server,
            rani,
            chat,
        };
        team.meet();
        team
    }

    fn meet(&mut self) {
        for _ in 0..2 {
            for device in [
                &mut self.rani,
                &mut self.dewi,
                &mut self.budi,
                &mut self.sari,
                &mut self.tablet,
            ] {
                device.settle(&mut self.server);
                oracle::check(device, &self.server);
                oracle::check_secrets(device, &self.server);
            }
        }
    }

    fn is_untroubled(&self) -> bool {
        let all = [&self.rani, &self.dewi, &self.budi, &self.sari, &self.tablet];
        all.iter().all(|it| it.refused.is_empty())
    }

    fn draft(&self, approvers: &[u64], is_in_order: bool) -> ApprovalDraft {
        ApprovalDraft {
            kind: ApprovalKind::Document,
            title: format!(" {TITLE}\0 "),
            note: format!("{NOTE}\n"),
            files: Vec::new(),
            approvers: approvers.iter().copied().map(MemberId).collect(),
            is_in_order,
            task: None,
            chat: Some((self.chat, None)),
        }
    }

    fn ask(&mut self, approvers: &[u64], is_in_order: bool) -> (ApprovalId, SetupChange) {
        let draft = self.draft(approvers, is_in_order);
        let (id, change) = self
            .rani
            .act(|it| it.ask_approval(draft))
            .expect("complete");
        (id, change.expect("something new"))
    }

    fn card(&self, id: ApprovalId) -> MessagePath {
        self.rani
            .root
            .approval(id)
            .and_then(|it| it.card)
            .expect("it")
    }
}

fn state(device: &Device, id: ApprovalId) -> Option<ApprovalState> {
    device.root.approval(id).map(crate::Approval::state)
}

fn answer(device: &mut Device, id: ApprovalId, is_yes: bool, reason: &str) -> Option<SetupChange> {
    device.act(|it| it.answer_approval(id, is_yes, reason))
}

fn last(device: &Device, chat: ConversationId) -> &Message {
    device.chat(chat).messages.last().expect("one")
}

fn waiting(device: &Device) -> Vec<&Command> {
    let queue = device.replica.queue.iter();
    queue.flat_map(|it| &it.batch.commands).collect()
}

/// More than a device holds after it.
fn talk_on(team: &mut Team) {
    for n in 0..15 {
        let chat = team.chat;
        team.budi.act(|it| it.post(chat, &format!("kata {n}")));
    }
    team.meet();
}

#[test]
fn only_whoever_asked_and_the_approvers_read_it() {
    let mut team = Team::new();
    let kind = ApprovalKind::Leave {
        from: 40,
        to: 41,
        leave: Some(LeaveType::Sick),
    };
    let draft = ApprovalDraft {
        kind,
        ..team.draft(&[DEWI, BUDI], false)
    };
    let asked = team.rani.act(|it| it.ask_approval(draft));
    let (id, _) = asked.expect("complete");
    assert!(matches!(
        waiting(&team.rani)[..],
        [Command::AskApproval(new)] if new.title == TITLE && new.note == NOTE && new.card.is_some()
    ));
    let own = last(&team.rani, team.chat).clone();
    assert_eq!(&*own.text(), TITLE, "at once");
    team.meet();
    for device in [&team.rani, &team.dewi, &team.budi, &team.tablet] {
        let approval = device.root.approval(id).expect("they may");
        assert_eq!((&*approval.title, &*approval.note), (TITLE, NOTE));
        assert_eq!(approval.kind, kind);
        assert_eq!(approval.card, Some(team.card(id)));
        assert_eq!(&*last(device, team.chat).text(), TITLE);
    }
    assert_eq!(team.dewi.root.approvals_for_me().len(), 1);
    let card = last(&team.sari, team.chat);
    assert_eq!(card.id, own.id);
    assert!(card.asked.as_deref().expect("a card").is_unseen());
    assert_eq!(&*card.text(), "");
    assert!(card.brings_card() && !card.is_free_for_task());
    assert_eq!(team.sari.root.setup.approvals.items.len(), 0);
    assert!(team.is_untroubled());

    let yes = answer(&mut team.dewi, id, true, "");
    assert!(yes.is_some());
    team.meet();
    assert_eq!(state(&team.rani, id), Some(ApprovalState::Waiting));
    assert!(
        answer(&mut team.budi, id, false, " ").is_none(),
        "a no owes a reason"
    );
    assert!(answer(&mut team.budi, id, false, "Kas-kosong").is_some());
    team.meet();
    for device in [&team.rani, &team.dewi, &team.budi, &team.tablet] {
        assert_eq!(state(device, id), Some(ApprovalState::Declined));
    }
    assert!(!String::from_utf8_lossy(&team.sari.saved_files()).contains("Kas-kosong"));
    assert!(team.is_untroubled());
}

#[test]
fn an_answer_can_be_taken_back_until_the_next_one_relies_on_it() {
    let mut team = Team::new();
    let (id, _) = team.ask(&[DEWI, BUDI], true);
    team.meet();
    assert!(
        answer(&mut team.budi, id, true, "").is_none(),
        "not his turn"
    );
    let yes = answer(&mut team.dewi, id, true, "Silakan").expect("her turn");
    team.meet();
    assert!(
        team.budi
            .root
            .approval(id)
            .expect("it")
            .is_turn_of(MemberId(BUDI))
    );
    // The time of the server is another one, which is no other answer.
    assert!(team.dewi.act(|it| it.undo_setup(yes)));
    assert!(matches!(
        waiting(&team.dewi)[..],
        [Command::TakeBackAnswer { .. }]
    ));
    team.meet();
    assert!(
        !team
            .budi
            .root
            .approval(id)
            .expect("it")
            .is_turn_of(MemberId(BUDI))
    );

    let yes = answer(&mut team.dewi, id, true, "").expect("again");
    team.meet();
    assert!(answer(&mut team.budi, id, true, "").is_some());
    team.meet();
    assert_eq!(state(&team.rani, id), Some(ApprovalState::Approved));
    assert!(!team.dewi.act(|it| it.undo_setup(yes)), "too late");
    assert_eq!(waiting(&team.dewi).len(), 0);
    assert!(team.is_untroubled());
}

#[test]
fn undoing_takes_the_card_along_until_somebody_answered() {
    let mut team = Team::new();
    let (id, asked) = team.ask(&[DEWI], false);
    let card = team.card(id);
    team.meet();
    assert!(team.rani.act(|it| it.undo_setup(asked)));
    let entries: Vec<_> = team.rani.replica.queue.iter().collect();
    let [entry] = entries[..] else {
        panic!("both in one batch");
    };
    assert!(matches!(
        entry.batch.commands[..],
        [
            Command::DeleteMessage { .. },
            Command::DeleteApproval { .. }
        ]
    ));
    team.meet();
    for device in [&team.rani, &team.dewi, &team.sari] {
        assert!(device.root.approval(id).is_none());
        assert!(device.root.message_at(card).is_none());
    }
    assert!(team.server.now().asked.all.is_empty());

    let (id, asked) = team.ask(&[DEWI], false);
    team.meet();
    assert!(answer(&mut team.dewi, id, true, "").is_some());
    team.meet();
    assert!(!team.rani.act(|it| it.undo_setup(asked)));
    assert_eq!(state(&team.rani, id), Some(ApprovalState::Approved));
    assert_eq!(&*last(&team.rani, team.chat).text(), TITLE);
    assert!(team.is_untroubled());
}

#[test]
fn only_whoever_asked_withdraws_it() {
    let mut team = Team::new();
    let (id, _) = team.ask(&[DEWI], false);
    let draft = team.draft(&[RANI], false);
    // The owner cannot help, although she may do everything else.
    let other = team.dewi.act(|it| it.ask_approval(draft)).expect("it").0;
    team.meet();
    assert!(team.rani.act(|it| it.withdraw_approval(other)).is_none());
    let change = team.rani.act(|it| it.withdraw_approval(id));
    team.meet();
    assert_eq!(state(&team.dewi, id), Some(ApprovalState::Withdrawn));
    assert!(answer(&mut team.dewi, id, true, "").is_none());
    assert!(
        team.rani
            .act(|it| it.undo_setup(change.expect("it waited")))
    );
    team.meet();
    assert_eq!(state(&team.dewi, id), Some(ApprovalState::Waiting));
    assert!(team.is_untroubled());
}

#[test]
fn the_delivery_can_come_before_the_answer() {
    let mut team = Team::new();
    let chat = team.chat;
    let root = team
        .rani
        .act(|it| it.post(chat, "Cuti").expect("a message"));
    team.meet();
    let draft = ApprovalDraft {
        chat: Some((chat, Some(root))),
        ..team.draft(&[DEWI], false)
    };
    let (id, asked) = team.rani.act(|it| it.ask_approval(draft)).expect("it");
    team.rani.save();
    assert!(team.rani.send());
    team.rani.reach(&mut team.server);
    team.rani.stream(&team.server);
    assert!(team.rani.receive());
    let replies = &team.rani.message(MessagePath::in_chat(chat, root)).replies;
    assert_eq!(replies.len(), 1);
    assert_eq!(&*replies[0].text(), TITLE);
    // It must not come back with the entry that still waits.
    assert!(team.rani.act(|it| it.undo_setup(asked.expect("new"))));
    team.rani.hear();
    assert!(team.rani.root.approval(id).is_none());
    team.meet();
    for device in [&team.rani, &team.dewi, &team.sari] {
        assert!(device.root.approval(id).is_none());
        assert!(
            device
                .message(MessagePath::in_chat(chat, root))
                .replies
                .is_empty()
        );
    }
    assert!(team.is_untroubled());
}

#[test]
fn everything_waits_without_a_connection() {
    let mut team = Team::new();
    let (known, _) = team.ask(&[DEWI, BUDI], false);
    team.meet();
    team.dewi.cut();
    assert!(answer(&mut team.dewi, known, true, "Boleh").is_some());
    let draft = ApprovalDraft {
        title: "Meja-baru".into(),
        ..team.draft(&[RANI], false)
    };
    let new = team.dewi.act(|it| it.ask_approval(draft)).expect("it").0;
    team.dewi.save();
    team.dewi.restart();
    assert!(team.dewi.root.approval(new).is_some());
    // Somebody else answers meanwhile.
    assert!(answer(&mut team.budi, known, true, "").is_some());
    team.budi.settle(&mut team.server);
    team.meet();
    for device in [&team.rani, &team.dewi, &team.tablet] {
        assert_eq!(state(device, known), Some(ApprovalState::Approved));
        assert!(device.root.approval(new).is_some());
    }
    assert!(team.budi.root.approval(new).is_none());
    assert!(team.is_untroubled());
}

#[test]
fn a_refused_request_leaves_nothing_but_its_words() {
    let mut team = Team::new();
    team.rani.cut();
    let (id, _) = team.ask(&[DEWI, BUDI], false);
    let draft = ApprovalDraft {
        chat: None,
        ..team.draft(&[BUDI], false)
    };
    team.rani
        .act(|it| it.ask_approval(draft))
        .expect("complete");
    assert!(team.rani.act(|it| it.withdraw_approval(id)).is_some());
    // Leaving him out would let one person decide for two.
    team.server.deactivate(BUDI);
    team.meet();
    let batches: Vec<_> = team
        .rani
        .refused
        .iter()
        .map(|it| it.batches.len())
        .collect();
    assert_eq!(batches, [2, 1]);
    assert_eq!(team.rani.refused[0].reason, RefusalReason::Unavailable);
    assert_eq!(team.rani.root.setup.approvals.items.len(), 0);
    let chat = team.rani.chat(team.chat);
    assert!(chat.messages.iter().all(|it| it.asked.is_none()));
    let words = team.rani.replica.unsent();
    let conversation = team.chat.on_wire().expect("on the server");
    let places: Vec<_> = words.iter().map(|it| it.place).collect();
    assert_eq!(
        places,
        [UnsentPlace::Message { conversation }, UnsentPlace::Approval]
    );
    assert!(words.iter().all(|it| it.text == format!("{TITLE}\n{NOTE}")));
}

#[test]
fn the_amount_of_a_refused_purchase_comes_back_too() {
    let mut team = Team::new();
    team.rani.cut();
    let draft = ApprovalDraft {
        kind: ApprovalKind::Purchase {
            amount: Amount::whole(45_000_000),
        },
        note: String::new(),
        ..team.draft(&[BUDI], false)
    };
    let asked = team.rani.act(|it| it.ask_approval(draft));
    assert!(asked.is_ok());
    team.server.deactivate(BUDI);
    team.meet();
    let words = team.rani.replica.unsent().iter();
    let words: Vec<_> = words.map(|it| it.text.as_str()).collect();
    assert_eq!(words, [format!("{TITLE}\n45000000")]);
}

#[test]
fn the_reason_of_a_refused_answer_is_kept_once() {
    let mut team = Team::new();
    let (id, _) = team.ask(&[DEWI], false);
    let (same, _) = team.ask(&[DEWI], false);
    team.meet();
    team.dewi.cut();
    let no = answer(&mut team.dewi, id, false, "Terlalu lama").expect("her turn");
    assert!(team.dewi.act(|it| it.undo_setup(no)));
    assert!(answer(&mut team.dewi, id, false, "Terlalu lama").is_some());
    assert!(answer(&mut team.dewi, same, true, "Boleh").is_some());
    // The other computer was faster, once with the same words.
    assert!(answer(&mut team.tablet, id, true, "").is_some());
    assert!(answer(&mut team.tablet, same, true, "Boleh").is_some());
    team.tablet.settle(&mut team.server);
    team.meet();
    assert_eq!(state(&team.dewi, id), Some(ApprovalState::Approved));
    let words = team.dewi.replica.unsent().iter();
    let words: Vec<_> = words.map(|it| (it.place, it.text.as_str())).collect();
    let approval = id.on_wire().expect("an ID");
    assert_eq!(words, [(UnsentPlace::Reason { approval }, "Terlalu lama")]);
    let long = "a".repeat(limits::APPROVAL_REASON + 1);
    let (id, _) = team.ask(&[DEWI], false);
    team.meet();
    assert!(answer(&mut team.dewi, id, false, &long).is_none());
}

#[test]
fn a_card_goes_nowhere_but_its_own_words_do() {
    let mut team = Team::new();
    let (id, _) = team.ask(&[DEWI], false);
    team.meet();
    let card = team.card(id);
    for device in [&team.rani, &team.dewi, &team.sari] {
        assert!(device.root.quote_of(card).is_none());
    }
    assert!(team.rani.act(|it| it.edit_message(card, "Tolong dicek")));
    team.meet();
    let shown = team.rani.message(card).text().into_owned();
    assert_eq!(shown, format!("Tolong dicek\n{TITLE}"));
    assert_eq!(&*team.sari.message(card).text(), "Tolong dicek");
    let quote = team.rani.root.quote_of(card).expect("it has words now");
    assert_eq!(&*quote.body, "Tolong dicek");
    let chat = team.chat;
    let to = crate::Destination::Conversation(chat);
    team.rani.act(|it| it.forward(quote, to, ""));
    team.meet();
    let passed = last(&team.sari, chat).quote.as_ref().expect("a quote");
    assert_eq!(&*passed.body, "Tolong dicek");
    // And away again.
    assert!(team.rani.act(|it| it.edit_message(card, "")));
    team.meet();
    assert_eq!(&*team.sari.message(card).text(), "");
    assert!(team.is_untroubled());
}

#[test]
fn the_card_and_the_request_part_and_meet_again() {
    let mut team = Team::new();
    let (id, _) = team.ask(&[DEWI], false);
    let card = team.card(id);
    team.meet();
    let gone = team.rani.act(|it| it.delete_message(card)).expect("hers");
    team.meet();
    assert!(
        team.dewi
            .root
            .approval(id)
            .expect("it stays")
            .card
            .is_none()
    );
    assert!(team.rani.act(|it| it.restore_message(&gone)));
    team.meet();
    assert_eq!(&*team.dewi.message(card).text(), TITLE);
    // One that is far up is a number until somebody scrolls there.
    talk_on(&mut team);
    let mut fresh = Device::new(DEWI, 9, &team.server);
    fresh.settle(&mut team.server);
    assert!(fresh.root.approval(id).expect("it").card.is_none());
    fresh.read_everything(&mut team.server);
    assert_eq!(fresh.root.approval(id).expect("it").card, Some(card));
    assert_eq!(&*fresh.message(card).text(), TITLE);
    let mut fresh = Device::new(SARI, 8, &team.server);
    fresh.read_everything(&mut team.server);
    assert_eq!(&*fresh.message(card).text(), "");
    assert!(team.is_untroubled());
}

#[test]
fn nothing_from_before_a_server_could_do_it_goes_out() {
    let mut team = Team::new();
    let draft = team.draft(&[DEWI], false);
    team.rani
        .replica
        .capabilities
        .retain(|it| *it != Capability::Approvals);
    team.rani
        .act(|it| it.ask_approval(draft))
        .expect("complete");
    assert_eq!(waiting(&team.rani).len(), 0);
    assert_eq!(team.rani.root.setup.approvals.items.len(), 0);
    let messages = &team.rani.chat(team.chat).messages;
    assert!(messages.iter().all(|it| it.asked.is_none()));
}

#[test]
fn a_copy_of_the_version_before_is_shown_until_a_snapshot_comes() {
    let mut team = Team::new();
    team.meet();
    let file = team.rani.replica.to_bytes().expect("a file");
    let file = String::from_utf8(file).expect("text");
    let this = format!("\"records\":{}", inupm_protocol::RECORDS);
    assert!(file.contains(&this));
    let file = file.replace(&this, "\"records\":6");
    let old = crate::sync::Replica::read(file.as_bytes()).expect("a good file");
    assert!(old.has_content() && old.needs_snapshot());
}

#[test]
fn an_item_goes_with_what_it_says() {
    let mut team = Team::new();
    let (id, _) = team.ask(&[DEWI, BUDI], true);
    team.meet();
    let approval = id.on_wire().expect("an ID");
    let has = |device: &Device, reason| device.replica.view.has_approval(approval, reason);
    let (asked, answered) = (InboxReason::Approval, InboxReason::Answered);
    assert!(has(&team.dewi, asked) && !has(&team.budi, asked));
    assert!(!has(&team.rani, answered));
    assert!(has(&team.sari, asked), "what is not here says nothing");
    let yes = answer(&mut team.dewi, id, true, "").expect("her turn");
    team.meet();
    assert!(has(&team.dewi, asked) && has(&team.budi, asked) && has(&team.rani, answered));
    assert!(team.dewi.act(|it| it.undo_setup(yes)));
    team.meet();
    assert!(!has(&team.budi, asked) && !has(&team.rani, answered));
}
