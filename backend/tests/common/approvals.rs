//! Asking for approval, and three applications that must always have what the
//! server has. Written from sections 85 to 87 of `docs/ARCHITECTURE.md` alone.

use inupm_protocol::{
    Approval, ApprovalCard, ApprovalId, ApprovalKind, Command, ConversationId, InboxItem,
    InboxReason, InboxSubject, MemberId, MessageId, NewApproval, Record, TaskId,
};

use super::{Copy, Live, Person, UNAVAILABLE, World, content, inbox::subject, message_id};

pub const TITLE: &str = "Rahasia-judul";
pub const NOTE: &str = "Rahasia-catatan";
pub const REASON: &str = "Rahasia-alasan";
pub const LAST: &str = "SELECT max(seq) FROM workspace_counters";
pub const STORED: &str = "SELECT (SELECT count(*) FROM approvals)
    + (SELECT count(*) FROM approval_people) + (SELECT count(*) FROM messages)
    + (SELECT count(*) FROM inbox_items)";

/// Requests whose `is_waiting` does not follow from their answers.
pub const STANDS_WRONG: &str = "SELECT count(*) FROM approvals a WHERE is_waiting <> (
    NOT is_withdrawn
    AND EXISTS (SELECT 1 FROM approval_people p WHERE p.approval_id = a.id AND is_yes IS NULL)
    AND NOT EXISTS (SELECT 1 FROM approval_people p WHERE p.approval_id = a.id AND NOT is_yes))";

pub fn approval_id() -> ApprovalId {
    content().into()
}

/// Everyone at once, without a task or a card.
pub fn new_approval(approvers: &[MemberId]) -> NewApproval {
    NewApproval {
        id: approval_id(),
        what: ApprovalKind::Document,
        title: TITLE.to_owned(),
        note: String::new(),
        files: Vec::new(),
        approvers: approvers.to_vec(),
        is_in_order: false,
        task: None,
        card: None,
    }
}

pub fn in_turn(approvers: &[MemberId]) -> NewApproval {
    NewApproval {
        is_in_order: true,
        ..new_approval(approvers)
    }
}

pub fn with_task(approvers: &[MemberId], task: TaskId) -> NewApproval {
    NewApproval {
        task: Some(task),
        ..new_approval(approvers)
    }
}

/// Also the ID of the card.
pub fn with_card(approvers: &[MemberId], conversation: ConversationId) -> (MessageId, NewApproval) {
    let id = message_id();
    let card = ApprovalCard {
        id,
        conversation,
        thread: None,
    };
    let new = NewApproval {
        card: Some(card),
        ..new_approval(approvers)
    };
    (id, new)
}

pub fn asks(new: &NewApproval) -> Command {
    Command::AskApproval(new.clone())
}

pub fn yes(approval: ApprovalId) -> Command {
    Command::AnswerApproval {
        approval,
        is_yes: true,
        reason: String::new(),
    }
}

pub fn no(approval: ApprovalId, reason: &str) -> Command {
    Command::AnswerApproval {
        approval,
        is_yes: false,
        reason: reason.to_owned(),
    }
}

pub fn takes_back(approval: ApprovalId) -> Command {
    Command::TakeBackAnswer { approval }
}

pub fn withdraws(approval: ApprovalId, is_withdrawn: bool) -> Command {
    Command::WithdrawApproval {
        approval,
        is_withdrawn,
    }
}

pub fn deletes(approval: ApprovalId) -> Command {
    Command::DeleteApproval { approval }
}

pub fn about(approval: ApprovalId) -> InboxSubject {
    InboxSubject::Approval { approval }
}

impl Person {
    pub async fn asks(&self, new: NewApproval) -> ApprovalId {
        self.act(asks(&new)).await;
        new.id
    }

    pub async fn cannot(&self, command: Command) {
        self.refused(command, UNAVAILABLE).await;
    }

    pub async fn has(&self, id: ApprovalId) -> bool {
        self.copy().await.approval(id).is_some()
    }
}

/// What is left after nobody may have done anything.
pub async fn nothing_changed(world: &World, was: [i64; 2]) {
    assert_eq!(
        [world.number(STORED).await, world.number(LAST).await],
        was,
        "nothing is left behind"
    );
}

/// The yes and no of everyone, in their order.
pub fn answers(approval: &Approval) -> Vec<Option<bool>> {
    let answers = approval.approvers.iter();
    answers
        .map(|it| it.answer.as_ref().map(|it| it.is_yes))
        .collect()
}

/// Whether somebody still has to answer, from the words of section 86.
pub fn is_waiting(approval: &Approval) -> bool {
    let answers = answers(approval);
    !approval.is_withdrawn && !answers.contains(&Some(false)) && answers.contains(&None)
}

/// What section 87 puts into the inbox of someone about one request.
pub fn expected_item(approval: &Approval, reader: MemberId) -> Option<(InboxReason, MemberId)> {
    if approval.by == reader {
        let given = approval.approvers.iter();
        let given = given.filter_map(|it| Some((it.answer.as_ref()?.at, it.member)));
        let last = given.max_by_key(|it| it.0)?;
        return Some((InboxReason::Answered, last.1));
    }
    let place = approval
        .approvers
        .iter()
        .position(|it| it.member == reader)?;
    let before = &answers(approval)[..place];
    let was_their_turn = !approval.is_in_order || before.iter().all(|it| *it == Some(true));
    was_their_turn.then_some((InboxReason::Approval, approval.by))
}

/// One application of each of the three, which only follows what it is sent.
pub struct Everyone {
    pub all: Vec<(Person, Copy, Option<Live>)>,
    /// What the connections that ended had said.
    pub heard: Vec<String>,
}

impl Everyone {
    pub async fn new(world: &World) -> Self {
        let mut all = Vec::new();
        for person in [&world.rani, &world.dewi, &world.budi] {
            let (copy, live) = person.inbox().await;
            all.push((person.clone(), copy, Some(live)));
        }
        Self {
            all,
            heard: vec![String::new(); 3],
        }
    }

    pub fn cut(&mut self, nth: usize) {
        if let Some(live) = self.all[nth].2.take() {
            self.heard[nth] += &live.heard;
        }
    }

    pub async fn follow(&mut self) {
        let last = self.all[0].0.snapshot().await.seq;
        for (person, copy, live) in &mut self.all {
            if live.is_none() {
                *live = Some(person.follow(copy).await);
            }
            copy.follow_to(live.as_mut().unwrap(), last).await;
        }
    }

    /// Everything that arrived is what a new application gets, and every inbox
    /// has what follows from the requests.
    pub async fn now(&mut self) {
        self.follow().await;
        for (person, copy, _) in &self.all {
            copy.must_match(person).await;
            for record in copy.records.values() {
                let Record::Approval(it) = record else {
                    continue;
                };
                let item = copy.item_about(it.id).map(|it| (it.reason, it.from));
                assert_eq!(item, expected_item(it, person.id), "{it:?}");
            }
        }
    }

    pub fn copy(&self, person: &Person) -> &Copy {
        let mut all = self.all.iter();
        &all.find(|it| it.0.id == person.id).unwrap().1
    }

    pub fn item(&self, person: &Person, id: ApprovalId) -> Option<&InboxItem> {
        self.copy(person).item_about(id)
    }
}

impl Copy {
    pub fn item_about(&self, id: ApprovalId) -> Option<&InboxItem> {
        let mut items = self.items().filter(|it| subject(it.source) == about(id));
        let item = items.next();
        assert!(items.next().is_none(), "one item for one person");
        item
    }
}
