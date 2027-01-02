//! What colleagues say in this mock. There is no server, so a colleague answers
//! what the current member wrote with a line from a small written list.

use std::collections::HashSet;

use inupm_protocol::Timestamp;

use crate::codec::stored;
use crate::{
    ApprovalId, CommentId, ConversationId, ConversationKind, DocCommentId, DocId, InboxItem,
    InboxReason, MemberId, Mentioned, Message, MessageId, MessagePath, Presence, ReactionKind,
    TaskId, Workspace, calls::asks_for_call,
};

/// Something the current member did that a colleague may answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// A message or a reply.
    Said(MessagePath),
    Commented(TaskId, CommentId),
    CommentedDoc(DocId, DocCommentId),
    Asked(ApprovalId),
    /// A task got another owner.
    Gave(TaskId),
}

/// Where someone is writing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkPlace {
    Chat(ConversationId),
    Thread(ConversationId, MessageId),
    Task(TaskId),
    Doc(DocId),
}

/// Someone else who writes something. Nobody says when they stop.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Heard {
    pub who: MemberId,
    pub place: TalkPlace,
    pub until: Timestamp,
    /// What they said there last. Once it is something else they are done.
    pub last: Option<MessageId>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Company {
    /// The last thing that nobody answered yet.
    cue: Option<Cue>,
    typing: Option<(MemberId, TalkPlace)>,
    /// Who writes something, as a server told a moment ago.
    pub(crate) heard: Vec<Heard>,
    /// Who has the application open, as long as a server tells.
    pub(crate) online: Option<HashSet<MemberId>>,
    /// Where someone said something last, and the message if it is one.
    pub(crate) fresh: Option<(TalkPlace, Option<MessageId>)>,
    /// How many lines were said, so that two answers in a row differ.
    said: usize,
    /// Who promised to call the current member.
    pub(crate) calls_back: Option<MemberId>,
}

const TO_QUESTION: [&str; 4] = [
    "Sebentar, saya cek dulu.",
    "Setahu saya begitu, tapi saya pastikan dulu.",
    "Menurut saya bisa. Kalau ada yang berubah, saya kabari di sini.",
    "Belum tahu. Saya tanyakan ke tim, nanti sore saya kabari.",
];
const TO_REQUEST: [&str; 4] = [
    "Siap, saya kerjakan.",
    "Baik, saya mulai setelah ini.",
    "Oke. Perkiraan selesai sore ini.",
    "Bisa. Saya kabari kalau sudah selesai.",
];
const TO_THANKS: [&str; 2] = ["Sama-sama.", "Sama-sama. Kabari saja kalau ada lagi."];
const TO_GREETING: [&str; 2] = ["Halo. Ada yang bisa saya bantu?", "Halo, silakan."];
const TO_CALL: [&str; 2] = [
    "Siap, saya telepon sekarang.",
    "Baik, saya telepon sebentar lagi.",
];
/// To the same, from someone who is in a call already.
const IN_A_CALL: &str = "Saya masih di panggilan lain. Nanti saya kabari di sini, ya.";
const TO_FILE: [&str; 2] = [
    "Sudah saya terima. Saya baca dulu, ya.",
    "Terima kasih, saya buka setelah rapat.",
];
const TO_NEWS: [&str; 4] = [
    "Oke, terima kasih kabarnya.",
    "Baik, saya catat.",
    "Siap.",
    "Oke, saya teruskan ke tim.",
];
const TO_TASK: [&str; 3] = [
    "Siap, saya ambil. Saya baca dulu detailnya.",
    "Baik, saya mulai besok pagi.",
    "Oke. Kalau ada yang kurang jelas, saya tanya di sini.",
];
const YES: [&str; 3] = ["Silakan lanjut.", "Setuju.", "Boleh, sudah saya baca."];
const NO: &str = "Tolong lengkapi rinciannya dulu, lalu ajukan lagi.";

const GREETINGS: [&str; 5] = ["halo", "hai", "pagi", "siang", "selamat"];
/// How many of the last authors may answer.
const FEW: usize = 6;

/// The lines that suit a text.
fn lines_for(text: &str) -> &'static [&'static str] {
    let text = text.to_lowercase();
    let mut words = text.split(|it: char| !it.is_alphanumeric());
    let first = words.clone().find(|word| !word.is_empty());
    let has = |wanted: &[&str]| words.any(|word| wanted.contains(&word));
    if text.contains('?') {
        &TO_QUESTION
    } else if text.contains("terima kasih") || text.contains("makasih") || text.contains("thanks") {
        &TO_THANKS
    } else if first.is_some_and(|word| GREETINGS.contains(&word)) && text.len() < 30 {
        &TO_GREETING
    } else if text.trim().is_empty() {
        &TO_FILE
    } else if { has }(&["tolong", "mohon", "bantu", "please"]) {
        &TO_REQUEST
    } else {
        &TO_NEWS
    }
}

impl Company {
    /// Nobody goes on writing or answering after a break.
    pub(crate) fn forget_moment(&mut self) {
        self.cue = None;
        self.typing = None;
        self.heard.clear();
        self.fresh = None;
    }
}

impl Workspace {
    /// People on a server answer for themselves.
    pub(crate) fn hope_for(&mut self, cue: Cue) {
        self.company.cue = (!self.is_on_server()).then_some(cue);
    }

    /// Hands over the last thing that a colleague may answer, once.
    pub fn take_cue(&mut self) -> Option<Cue> {
        self.company.cue.take()
    }

    pub fn has_cue(&self) -> bool {
        self.company.cue.is_some()
    }

    /// Whoever is writing something there now.
    pub fn typing_in(&self, place: TalkPlace) -> Option<MemberId> {
        let mut heard = self.company.heard.iter().rev();
        let heard = heard.find(|it| it.place == place).map(|it| it.who);
        let typing = self.company.typing.filter(|(_, at)| *at == place);
        heard.or(typing.map(|(who, _)| who))
    }

    /// What someone lets others know about themselves now. Nothing while nobody
    /// can tell whether they are there.
    pub fn presence_of(&self, id: MemberId) -> Option<Presence> {
        let chosen = self.member(id)?.presence;
        if !self.is_on_server() || id == self.me {
            return Some(chosen);
        }
        let online = self.company.online.as_ref()?;
        Some(if online.contains(&id) {
            chosen
        } else {
            Presence::Offline
        })
    }

    /// The last message of someone in a place.
    pub(crate) fn last_by(&self, who: MemberId, place: TalkPlace) -> Option<MessageId> {
        let messages = match place {
            TalkPlace::Chat(chat) => &self.conversation(chat)?.messages,
            TalkPlace::Thread(chat, root) => &self.message(chat, root)?.replies,
            TalkPlace::Task(_) | TalkPlace::Doc(_) => return None,
        };
        let mut messages = messages.iter().rev();
        messages.find(|it| it.author == who).map(|it| it.id)
    }

    pub(crate) fn hear_typing(&mut self, heard: Heard) {
        let all = &mut self.company.heard;
        all.retain(|it| (it.who, it.place) != (heard.who, heard.place));
        all.push(heard);
    }

    /// Forgets who stopped writing: what they wrote is here, or they went away,
    /// or it is long enough ago at `now`. Returns whether that was anyone.
    pub fn forget_typing(&mut self, now: Option<Timestamp>) -> bool {
        if self.company.heard.is_empty() {
            return false;
        }
        let online = self.company.online.as_ref();
        let goes_on = |it: &Heard| {
            now.is_none_or(|now| now < it.until)
                && online.is_some_and(|online| online.contains(&it.who))
                && self.last_by(it.who, it.place) == it.last
        };
        let heard = self.company.heard.iter().copied();
        let heard: Vec<_> = heard.filter(goes_on).collect();
        let is_changed = heard.len() != self.company.heard.len();
        self.company.heard = heard;
        is_changed
    }

    /// When someone stops writing by themselves next.
    pub fn typing_until(&self) -> Option<Timestamp> {
        self.company.heard.iter().map(|it| it.until).min()
    }

    /// Whether someone would see a message soon.
    pub(crate) fn is_reachable(&self, id: MemberId) -> bool {
        id != self.me
            && self.is_active(id)
            && self.quiet_until(id).is_none()
            && self
                .presence_of(id)
                .is_some_and(|it| it != Presence::Offline)
    }

    /// The first person that a text calls who could answer in a conversation.
    fn called_by(&self, text: &str, chat: Option<ConversationId>) -> Option<MemberId> {
        let chat = chat.and_then(|id| self.conversation(id));
        let mut called = self.mentions(text).into_iter();
        called.find_map(|(_, who)| match who {
            Mentioned::Member(id) => {
                let is_there = chat.is_none_or(|chat| chat.members.contains(&id));
                (is_there && self.is_reachable(id)).then_some(id)
            }
            _ => None,
        })
    }

    /// Whether what a cue is about still takes an answer.
    fn takes_answers(&self, cue: Cue) -> bool {
        match cue {
            Cue::Commented(id, _) => self.can_comment_on(id),
            Cue::Gave(id) => self.can_change_task(id),
            Cue::CommentedDoc(id, _) => {
                let doc = self.doc(id);
                doc.is_some_and(|doc| self.can_comment_docs(doc.home))
            }
            Cue::Said(_) | Cue::Asked(_) => true,
        }
    }

    /// Whoever answers a cue. Nobody does if everyone is away.
    pub fn who_answers(&self, cue: Cue) -> Option<MemberId> {
        if !self.takes_answers(cue) {
            return None;
        }
        match cue {
            Cue::Said(path) => self.who_replies(path),
            Cue::Commented(id, comment) => {
                let task = self.task(id).filter(|_| !self.is_private_task(id))?;
                let comment = task.comment(comment)?;
                let answered = comment.answers.and_then(|id| task.comment(id));
                let others = task.comments.iter().rev().map(|it| it.author);
                self.called_by(&comment.body, None).or_else(|| {
                    let people = answered.map(|it| it.author).into_iter();
                    let people = people.chain([task.owner]).chain(others);
                    let mut people = people.chain(task.helpers.iter().copied());
                    people.find(|id| self.is_reachable(*id))
                })
            }
            Cue::CommentedDoc(id, comment) => {
                let doc = self.doc(id)?;
                let comment = doc.comment(comment)?;
                let words = comment.answers.last().map_or(&comment.body, |it| &it.body);
                let others = comment.answers.iter().rev().map(|it| it.author);
                self.called_by(words, None).or_else(|| {
                    let people = others.chain([comment.author, doc.author]);
                    let mut people = people.chain(doc.versions().map(|it| it.by));
                    people.find(|id| self.is_reachable(*id))
                })
            }
            Cue::Asked(id) => {
                let mut asked = self.approval(id)?.waits_for();
                asked.find(|id| self.is_reachable(*id))
            }
            Cue::Gave(id) => {
                let task = self.task(id)?;
                Some(task.owner).filter(|id| self.is_reachable(*id))
            }
        }
    }

    fn who_replies(&self, path: MessagePath) -> Option<MemberId> {
        let message = self.message_at(path).filter(|it| it.is_posted())?;
        let chat = self.conversation(path.chat)?;
        if let ConversationKind::Direct(id) = chat.kind {
            return self.is_reachable(id).then_some(id);
        }
        if let Some(id) = self.called_by(&message.body, Some(path.chat)) {
            return Some(id);
        }
        let can_answer = |id: &MemberId| chat.members.contains(id) && self.is_reachable(*id);
        if let Some(parent) = path.parent.and_then(|id| self.message(path.chat, id)) {
            let before = parent.replies.iter().rev().map(|it| it.author);
            return before.chain([parent.author]).find(can_answer);
        }
        chat.recent_authors(FEW).into_iter().find(can_answer)
    }

    /// Whether the answer to a cue is only a sign: nobody has to say anything
    /// about news that calls nobody.
    fn is_worth_a_sign(&self, message: &Message, path: MessagePath) -> bool {
        let chat = self.conversation(path.chat);
        let is_direct = chat.is_some_and(|it| matches!(it.kind, ConversationKind::Direct(_)));
        !is_direct
            && path.parent.is_none()
            && !message.body.contains('?')
            && self.called_by(&message.body, Some(path.chat)).is_none()
    }

    /// Shows that a colleague writes an answer. Returns false if the answer
    /// needs no words.
    pub fn start_typing(&mut self, cue: Cue) -> bool {
        let Some(who) = self.who_answers(cue) else {
            return false;
        };
        let place = match cue {
            Cue::Said(path) => {
                let message = self.message_at(path);
                if message.is_none_or(|it| self.is_worth_a_sign(it, path)) {
                    return false;
                }
                path.parent.map_or(TalkPlace::Chat(path.chat), |parent| {
                    TalkPlace::Thread(path.chat, parent)
                })
            }
            Cue::Commented(id, _) | Cue::Gave(id) => TalkPlace::Task(id),
            Cue::CommentedDoc(id, _) => TalkPlace::Doc(id),
            Cue::Asked(_) => return false,
        };
        self.company.typing = Some((who, place));
        true
    }

    /// Lets a colleague answer. Nothing happens if what they would answer is
    /// gone by now.
    pub fn answer_cue(&mut self, cue: Cue) -> bool {
        self.company.typing = None;
        let Some(who) = self.who_answers(cue) else {
            return false;
        };
        let turn = self.company.said;
        self.company.said += 1;
        let pick = |lines: &'static [&'static str]| lines[turn % lines.len()];
        match cue {
            Cue::Said(path) => {
                let Some(message) = self.message_at(path) else {
                    return false;
                };
                if self.is_worth_a_sign(message, path) {
                    let kinds = [ReactionKind::Agree, ReactionKind::Seen, ReactionKind::Done];
                    return self.react_by(path, &kinds[turn % kinds.len()], who);
                }
                let is_direct = path.parent.is_none()
                    && self.conversation(path.chat).map(|it| it.kind)
                        == Some(ConversationKind::Direct(who));
                if is_direct && asks_for_call(&message.body) {
                    if self.is_talking(who) {
                        return self.say_by(path.chat, None, who, IN_A_CALL).is_some();
                    }
                    self.company.calls_back = Some(who);
                    return self.say_by(path.chat, None, who, pick(&TO_CALL)).is_some();
                }
                let line = pick(lines_for(&message.body));
                self.say_by(path.chat, path.parent, who, line).is_some()
            }
            Cue::Commented(task, comment) => {
                let words = self.task(task).and_then(|it| it.comment(comment));
                let line = pick(lines_for(&words.map_or_default(|it| it.body.clone())));
                self.company.fresh = Some((TalkPlace::Task(task), None));
                self.comment_by(task, Some(comment), who, line, Vec::new())
                    .is_some()
            }
            Cue::CommentedDoc(doc, comment) => {
                let said = self.doc(doc).and_then(|it| it.comment(comment));
                let words = said.map_or_default(|it| {
                    let last = it.answers.last();
                    last.map_or_else(|| it.body.clone(), |it| it.body.clone())
                });
                let line = pick(lines_for(&words));
                self.company.fresh = Some((TalkPlace::Doc(doc), None));
                self.answer_doc_comment_by(doc, comment, line, (who, self.now()))
            }
            Cue::Asked(id) => {
                // Now and then someone wants to know more.
                let is_yes = turn % 4 != 3;
                let line = if is_yes { pick(&YES) } else { NO };
                self.answer_approval_by(id, who, is_yes, line).is_some()
            }
            Cue::Gave(task) => {
                let line = pick(&TO_TASK);
                self.company.fresh = Some((TalkPlace::Task(task), None));
                self.comment_by(task, None, who, line, Vec::new()).is_some()
            }
        }
    }

    /// Where someone said something that was not looked at yet.
    pub fn fresh_place(&self) -> Option<TalkPlace> {
        self.company.fresh.map(|(place, _)| place)
    }

    /// What came while a conversation was out of sight stays marked as new.
    pub(crate) fn forget_fresh(&mut self, chat: ConversationId) {
        let is_there = |(place, _): &(TalkPlace, _)| *place == TalkPlace::Chat(chat);
        self.company.fresh = self.company.fresh.filter(|it| !is_there(it));
    }

    /// The current member watched it being said, so it is no news.
    pub fn see_fresh(&mut self) -> bool {
        let Some((place, id)) = self.company.fresh.take() else {
            return false;
        };
        match place {
            TalkPlace::Chat(chat) => {
                if let Some(chat) = self
                    .conversation_mut(chat)
                    .filter(|it| it.first_unread == id)
                {
                    (chat.first_unread, chat.unread) = (None, 0);
                }
                let is_this =
                    |item: &InboxItem| item.source.path().is_some_and(|it| Some(it.id) == id);
                self.read_inbox(true, is_this);
                // Nothing unread is there to tell the server that they saw it.
                let mut items = self.inbox.iter();
                if items.any(|it| it.reason == InboxReason::MissedCall && is_this(it)) {
                    self.wish_mentions_read(chat);
                }
            }
            TalkPlace::Thread(chat, parent) => _ = self.read_thread(chat, parent),
            TalkPlace::Task(task) => _ = self.read_task(task),
            TalkPlace::Doc(doc) => _ = self.read_doc(doc),
        }
        true
    }

    /// Adds what someone else says in a conversation or a thread.
    pub fn say_by(
        &mut self,
        chat: ConversationId,
        parent: Option<MessageId>,
        author: MemberId,
        body: &str,
    ) -> Option<MessagePath> {
        let body = body.trim();
        let place = self.conversation(chat)?;
        let can_say = place.members.contains(&author) && !place.is_archived;
        if body.is_empty() || !can_say || author == self.me {
            return None;
        }
        self.speak(chat, parent, author, body)
    }

    /// Adds what a colleague, a rule, or an app says.
    pub(crate) fn speak(
        &mut self,
        chat: ConversationId,
        parent: Option<MessageId>,
        author: MemberId,
        body: &str,
    ) -> Option<MessagePath> {
        let now = self.now();
        let id = self.next_message_id();
        let message = Message::new(id, author, now, body);
        let conversation = self.conversation_mut(chat)?;
        if let Some(parent) = parent {
            let mut messages = conversation.messages.iter_mut();
            let thread = messages.find(|it| it.id == parent)?;
            let last = thread.replies.last().map_or(parent, |reply| reply.id);
            thread.replies.push(message);
            // Everything before this one was seen, if nothing says otherwise.
            self.thread_mark_mut(chat, parent).seen.get_or_insert(last);
        } else {
            conversation.first_unread.get_or_insert(id);
            conversation.messages.push(message);
        }
        let path = MessagePath { chat, parent, id };
        let place = parent.map_or(TalkPlace::Chat(chat), |parent| {
            TalkPlace::Thread(chat, parent)
        });
        self.company.fresh = Some((place, Some(id)));
        self.note_message(path);
        self.hear_message(path);
        Some(path)
    }
}

stored! {
    struct Company { said, calls_back } except {
        cue = None, typing = None, heard = Vec::new(), online = None,
        fresh = None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ApprovalDraft, ApprovalKind, InboxReason, ProjectId, TaskDraft, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const RANI: MemberId = MemberId(2);
    const WITH_RANI: ConversationId = ConversationId(102);

    /// Lets a colleague answer. Returns where they were writing.
    fn answer(data: &mut Workspace) -> Option<MemberId> {
        let cue = data.take_cue().expect("something to answer");
        let who = data.who_answers(cue);
        data.start_typing(cue);
        data.answer_cue(cue);
        who
    }

    #[test]
    fn a_direct_message_is_answered_with_a_typing_sign() {
        let mut data = mock::workspace();
        assert!(!data.has_cue());
        data.post(WITH_RANI, "Terima kasih ya");
        let cue = data.take_cue().expect("something to answer");
        assert!(data.start_typing(cue) && !data.has_cue());
        let place = TalkPlace::Chat(WITH_RANI);
        assert_eq!(data.typing_in(place), Some(RANI));
        assert_eq!(data.typing_in(TalkPlace::Chat(LAUNCH)), None);
        assert!(data.answer_cue(cue));
        assert_eq!(data.typing_in(place), None);
        let chat = data.conversation(WITH_RANI).expect("the chat");
        let last = chat.messages.last().expect("an answer");
        assert_eq!(last.author, RANI);
        assert!(TO_THANKS.contains(&&*last.body));
        assert!(!data.has_cue());
    }

    #[test]
    fn a_channel_answers_whoever_is_called_and_nods_at_plain_news() {
        let mut data = mock::workspace();
        data.post(LAUNCH, "@Farhan, tolong cek printer label");
        assert_eq!(answer(&mut data), Some(MemberId(8)));
        let plain = data.post(LAUNCH, "Rapat dipindah ke jam 3").expect("said");
        answer(&mut data);
        let message = data.message(LAUNCH, plain).expect("said");
        assert_eq!(message.reactions.len(), 1);
        // Dewi wants to be left alone, so someone else answers.
        data.post(LAUNCH, "@Dewi, sudah selesai?");
        let who = answer(&mut data).expect("someone");
        assert_ne!(who, MemberId(3));
    }

    #[test]
    fn what_is_said_in_front_of_someone_is_no_news() {
        let mut data = mock::workspace();
        data.mark_read(WITH_RANI);
        let is_unread = |data: &Workspace| {
            data.conversation(WITH_RANI)
                .is_some_and(crate::Conversation::is_unread)
        };
        data.say_by(WITH_RANI, None, RANI, "Sudah saya kirim.");
        assert_eq!(data.fresh_place(), Some(TalkPlace::Chat(WITH_RANI)));
        assert!(is_unread(&data) && data.see_fresh() && !is_unread(&data));
        assert!(data.take_arrivals().is_empty() && !data.see_fresh());

        // The line above older news stays where it is.
        data.say_by(WITH_RANI, None, RANI, "Satu lagi.");
        data.say_by(WITH_RANI, None, RANI, "Sudah.");
        assert!(data.see_fresh() && is_unread(&data));
    }

    #[test]
    fn nobody_answers_what_is_gone_or_was_never_sent() {
        let mut data = mock::workspace();
        let id = data.post(WITH_RANI, "Salah kirim").expect("said");
        let cue = data.take_cue().expect("a cue");
        data.start_typing(cue);
        data.delete_message(MessagePath::in_chat(WITH_RANI, id));
        assert!(!data.answer_cue(cue));
        assert_eq!(data.typing_in(TalkPlace::Chat(WITH_RANI)), None);
        data.set_connection(crate::Connection::Offline);
        data.post(WITH_RANI, "Halo");
        let cue = data.take_cue().expect("a cue");
        assert_eq!(data.who_answers(cue), None);
        // Tio is on leave.
        let tio = data.direct_with(MemberId(10)).expect("a chat");
        data.set_connection(crate::Connection::Online);
        data.post(tio, "Halo");
        let cue = data.take_cue().expect("a cue");
        assert_eq!(data.who_answers(cue), None);
    }

    #[test]
    fn comments_tasks_and_requests_are_answered_too() {
        let mut data = mock::workspace();
        let draft = TaskDraft {
            title: "Cek rak".into(),
            ..TaskDraft::blank(ProjectId(1), RANI)
        };
        let task = data.create_task(&draft).expect("a task");
        assert_eq!(answer(&mut data), Some(RANI));
        data.comment(task, "Bisa selesai hari ini?");
        assert_eq!(answer(&mut data), Some(RANI));
        let count = data.task(task).map(|it| it.comments.len());
        assert_eq!(count, Some(3));

        let draft = ApprovalDraft {
            kind: ApprovalKind::Other,
            title: "Akses gudang".into(),
            note: String::new(),
            files: Vec::new(),
            approvers: vec![RANI],
            is_in_order: false,
            task: None,
            chat: None,
        };
        let (id, _) = data.ask_approval(draft).expect("complete");
        assert_eq!(answer(&mut data), Some(RANI));
        let approval = data.approval(id).expect("it exists");
        assert_eq!(approval.waits_for().count(), 0);
        let first = data.inbox().next().map(|item| item.reason);
        assert_eq!(first, Some(InboxReason::Answered));
    }

    #[test]
    fn a_line_suits_what_was_said() {
        for (text, lines) in [
            ("Sudah sampai?", &TO_QUESTION[..]),
            ("Tolong kirim fotonya", &TO_REQUEST),
            ("terima kasih banyak", &TO_THANKS),
            ("Halo Rani", &TO_GREETING),
            ("", &TO_FILE),
            ("Truk sudah berangkat", &TO_NEWS),
        ] {
            assert_eq!(lines_for(text), lines, "{text}");
        }
    }
}
