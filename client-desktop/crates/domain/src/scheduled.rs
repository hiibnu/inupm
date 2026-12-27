//! Messages that wait for their time.

use crate::codec::stored;
use std::{borrow::Cow, sync::Arc};

use inupm_protocol::Command;

use crate::{
    Attachment, ConversationId, DraftPlace, MessageId, MessagePath, Moment, ScheduledId, Workspace,
    files::words_or_names, keep::put_back,
};

const MORNING: u32 = 9;

/// Where a message will go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SendPlace {
    pub chat: ConversationId,
    /// The first message of the thread, for a reply.
    pub parent: Option<MessageId>,
    /// Whether a reply is also shown in the conversation.
    pub is_also_in_chat: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheduled {
    pub id: ScheduledId,
    pub place: SendPlace,
    pub text: Arc<str>,
    pub files: Vec<Attachment>,
    pub at: Moment,
    /// What a reply will be called in the conversation, fixed on a server when
    /// it is planned.
    pub(crate) echo: Option<MessageId>,
    /// Why a server could not send it.
    pub problem: Option<SendProblem>,
    /// Whether somebody was told about the problem.
    pub(crate) is_told: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendProblem {
    /// The conversation is there, but this person may not write in it.
    Closed,
    /// The conversation, the thread, or the task is out of sight or deleted.
    Gone,
}

impl SendPlace {
    pub fn chat(chat: ConversationId) -> Self {
        Self {
            chat,
            parent: None,
            is_also_in_chat: false,
        }
    }

    pub fn thread(chat: ConversationId, parent: MessageId) -> Self {
        Self {
            parent: Some(parent),
            ..Self::chat(chat)
        }
    }

    /// Where its words stand while someone writes them.
    pub fn draft_place(self) -> DraftPlace {
        let chat = DraftPlace::Chat(self.chat);
        let thread = |parent| DraftPlace::Thread(self.chat, parent);
        self.parent.map_or(chat, thread)
    }

    /// Whether both lead to the same list of messages.
    pub fn is_same(self, other: Self) -> bool {
        (self.chat, self.parent) == (other.chat, other.parent)
    }
}

impl Moment {
    /// The times that people choose most: tomorrow morning and Monday morning.
    /// On a Sunday they are one.
    pub fn next_mornings(self) -> (Moment, Option<Moment>) {
        let tomorrow = Self::new(self.day() + 1, MORNING, 0);
        let monday = Self::new(self.day() + 7 - self.weekday(), MORNING, 0);
        (tomorrow, (monday != tomorrow).then_some(monday))
    }
}

impl Scheduled {
    /// The words, or the names of the files if there are none.
    pub fn words(&self) -> Cow<'_, str> {
        words_or_names(&self.text, &self.files)
    }
}

impl Workspace {
    fn can_send_to(&self, place: SendPlace) -> bool {
        let thread = place.parent.map(|parent| self.message(place.chat, parent));
        let is_open = match place.parent {
            Some(_) => self.can_write(place.chat),
            None => self.can_post(place.chat),
        };
        is_open && thread.is_none_or(|parent| parent.is_some())
    }

    /// Keeps a message until its time. Blank text and a time that has passed
    /// schedule nothing.
    pub fn schedule(&mut self, place: SendPlace, text: &str, at: Moment) -> Option<ScheduledId> {
        self.schedule_with(place, text, Vec::new(), at)
    }

    fn schedule_with(
        &mut self,
        place: SendPlace,
        text: &str,
        files: Vec<Attachment>,
        at: Moment,
    ) -> Option<ScheduledId> {
        let text = text.trim();
        if text.is_empty() && files.is_empty() || at <= self.now() || !self.can_send_to(place) {
            return None;
        }
        let id = self.mint_id();
        let echo = id.filter(|_| place.is_also_in_chat && place.parent.is_some());
        let echo = echo.and_then(|_| self.mint_id()).map(MessageId);
        let id = ScheduledId(id.unwrap_or_else(|| self.next_keep()));
        self.scheduled.push(Scheduled {
            id,
            place,
            text: text.into(),
            files,
            at,
            echo,
            problem: None,
            is_told: false,
        });
        Some(id)
    }

    /// Keeps what stands in the draft of a place until its time.
    pub fn schedule_draft(&mut self, place: SendPlace, at: Moment) -> Option<ScheduledId> {
        let draft = self.draft(place.draft_place())?.clone();
        let id = self.schedule_with(place, &draft.text, draft.files, at)?;
        self.discard_draft(place.draft_place());
        Some(id)
    }

    /// Takes back [`Self::schedule_draft`], unless someone is already writing
    /// the next message there.
    pub fn unschedule(&mut self, id: ScheduledId) -> bool {
        let Some(gone) = self.cancel_scheduled(id) else {
            return false;
        };
        let place = gone.place.draft_place();
        let mut files = gone.files.clone();
        if self.is_on_server() {
            // It keeps the old ones for the message that waited.
            for file in &mut files {
                file.id = self.next_file_id();
            }
        }
        if self.resume(place, &gone.text, files) {
            return true;
        }
        self.restore_scheduled(gone);
        false
    }

    pub fn scheduled(&self, id: ScheduledId) -> Option<&Scheduled> {
        self.scheduled.iter().find(|it| it.id == id)
    }

    /// Everything that waits, the next one first. What belongs to a deleted
    /// thread waits out of sight for its return, until a server gave up on it:
    /// then its words can be found here alone.
    pub fn all_scheduled(&self) -> Vec<&Scheduled> {
        let waiting = self.scheduled.iter().filter(|it| {
            let parent = it.place.parent;
            it.problem.is_some()
                || self.is_visible(it.place.chat)
                    && parent.is_none_or(|parent| self.message(it.place.chat, parent).is_some())
        });
        let mut waiting: Vec<_> = waiting.collect();
        waiting.sort_by_key(|it| (it.at, it.id));
        waiting
    }

    /// What waits for one conversation or one thread.
    pub fn scheduled_for(&self, place: SendPlace) -> Vec<&Scheduled> {
        let mut waiting = self.all_scheduled();
        waiting.retain(|it| it.place.is_same(place));
        waiting
    }

    /// Whether its time has come and it could not be sent, for example because
    /// the channel was archived.
    pub fn is_stuck(&self, scheduled: &Scheduled) -> bool {
        if self.is_on_server() {
            return scheduled.problem.is_some();
        }
        scheduled.at <= self.now() && !self.can_send_to(scheduled.place)
    }

    /// Changes the text. Blank text is ignored without files. Returns the text before.
    pub fn edit_scheduled(&mut self, id: ScheduledId, text: &str) -> Option<Arc<str>> {
        let text = text.trim();
        let scheduled = self.scheduled.iter_mut().find(|it| it.id == id)?;
        if text.is_empty() && scheduled.files.is_empty() || &*scheduled.text == text {
            return None;
        }
        Some(std::mem::replace(&mut scheduled.text, text.into()))
    }

    /// Gives it another time that is still to come. Returns the time before.
    pub fn move_scheduled(&mut self, id: ScheduledId, at: Moment) -> Option<Moment> {
        let now = self.now();
        let scheduled = self.scheduled.iter_mut().find(|it| it.id == id)?;
        if at <= now || scheduled.at == at {
            return None;
        }
        (scheduled.problem, scheduled.is_told) = (None, false);
        Some(std::mem::replace(&mut scheduled.at, at))
    }

    /// What a server could not send, each once.
    pub fn take_unsendable(&mut self) -> Vec<Scheduled> {
        let news = self.scheduled.iter_mut();
        let news = news.filter(|it| it.problem.is_some() && !it.is_told);
        news.map(|it| {
            it.is_told = true;
            it.clone()
        })
        .collect()
    }

    pub fn cancel_scheduled(&mut self, id: ScheduledId) -> Option<Scheduled> {
        let ix = self.scheduled.iter().position(|it| it.id == id)?;
        Some(self.scheduled.remove(ix))
    }

    /// Takes back [`Self::cancel_scheduled`].
    pub fn restore_scheduled(&mut self, scheduled: Scheduled) -> bool {
        put_back(&mut self.scheduled, scheduled, |it| it.id.0)
    }

    /// Sends a message now, whatever its time. A server may just have done that
    /// itself, so it is asked and sends it only once.
    pub fn send_scheduled(&mut self, id: ScheduledId) -> Option<MessagePath> {
        let Scheduled {
            place, text, files, ..
        } = self.scheduled(id)?.clone();
        if !self.can_send_to(place) {
            return None;
        }
        let chat = place.chat;
        if self.is_on_server() {
            let message = MessageId(id.0);
            let command = Command::SendScheduled {
                message: message.on_wire()?,
            };
            return self.wish(command).then_some(MessagePath {
                chat,
                parent: place.parent,
                id: message,
            });
        }
        let sent = if let Some(parent) = place.parent {
            self.reply_with(chat, parent, &text, files, place.is_also_in_chat)
        } else {
            // Its author may be somewhere else, so this reads nothing.
            let message = self.compose(chat, &text, files.is_empty());
            message.and_then(|mut message| {
                message.files = files;
                self.send(chat, message)
            })
        }?;
        self.scheduled.retain(|it| it.id != id);
        Some(MessagePath {
            chat,
            parent: place.parent,
            id: sent,
        })
    }

    /// Takes back [`Self::send_scheduled`]. On a server the ID belongs to the
    /// message for good, and so do its files, so its words wait as a new one.
    pub fn unsend(&mut self, path: MessagePath, known: Scheduled) -> bool {
        if !self.is_on_server() {
            return self.delete_message(path).is_some() && self.restore_scheduled(known);
        }
        let Scheduled {
            place, text, at, ..
        } = known;
        // Its time may have passed, and the draft be another one by now.
        let has_room = at > self.now() || self.draft(place.draft_place()).is_none();
        if !has_room || self.delete_message(path).is_none() {
            return false;
        }
        self.schedule(place, &text, at).is_some()
            || self.resume(place.draft_place(), &text, Vec::new())
    }

    /// Sends everything whose time has come. What cannot be sent stays. A
    /// server does that itself, once for all devices.
    pub fn send_due(&mut self) -> Vec<MessagePath> {
        if self.is_on_server() {
            return Vec::new();
        }
        let now = self.now();
        let mut due: Vec<_> = self.scheduled.iter().filter(|it| it.at <= now).collect();
        due.sort_by_key(|it| (it.at, it.id));
        let due: Vec<_> = due.into_iter().map(|it| it.id).collect();
        due.into_iter()
            .filter_map(|id| self.send_scheduled(id))
            .collect()
    }

    /// Minutes until the next message is due.
    pub fn next_send(&self) -> Option<u32> {
        if self.is_on_server() {
            return None;
        }
        let now = self.now();
        let times = self.scheduled.iter().filter(|it| it.at > now);
        times.map(|it| it.at.minutes_since(now)).min()
    }
}

stored! {
    struct Scheduled { id, place, text, files, at, echo, problem, is_told }
    struct SendPlace { chat, parent, is_also_in_chat }
}

stored! {
    enum SendProblem { Closed, Gone }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorkClock, mock};

    const LAUNCH: ConversationId = ConversationId(1);

    fn later(data: &Workspace, minutes: u32) -> Moment {
        data.now().plus_minutes(minutes)
    }

    fn go_to(data: &mut Workspace, at: Moment) {
        data.clock = WorkClock::starting_at(at);
    }

    fn quiet() -> Workspace {
        let mut data = mock::workspace();
        data.scheduled.clear();
        data
    }

    #[test]
    fn mornings_are_in_the_future_and_never_the_same() {
        // The mock calendar starts on a Thursday.
        let thursday = Moment::new(0, 15, 0);
        let (tomorrow, monday) = thursday.next_mornings();
        assert_eq!(tomorrow, Moment::new(1, 9, 0));
        assert_eq!(monday, Some(Moment::new(4, 9, 0)));
        let sunday = Moment::new(3, 8, 0);
        assert_eq!(sunday.next_mornings(), (Moment::new(4, 9, 0), None));
        let monday = Moment::new(4, 8, 0);
        assert_eq!(monday.next_mornings().1, Some(Moment::new(11, 9, 0)));
    }

    #[test]
    fn a_message_is_sent_once_when_its_time_comes() {
        let mut data = quiet();
        let place = SendPlace::chat(LAUNCH);
        let count = |data: &Workspace| data.conversation(LAUNCH).expect("a chat").messages.len();
        let before = count(&data);
        let second = data.schedule(place, "kedua", later(&data, 90));
        let first = data
            .schedule(place, " pertama ", later(&data, 60))
            .expect("it");
        assert!(data.schedule(place, "  ", later(&data, 60)).is_none());
        assert!(data.schedule(place, "lampau", data.now()).is_none());
        assert_eq!(data.next_send(), Some(60));
        assert_eq!(data.all_scheduled()[0].id, first);
        assert_eq!(data.send_due(), []);

        let at = later(&data, 60);
        go_to(&mut data, at);
        let sent = data.send_due();
        assert_eq!(sent.len(), 1);
        let message = data.message_at(sent[0]).expect("the message");
        assert_eq!((&*message.body, message.at), ("pertama", at));
        assert_eq!(count(&data), before + 1);
        assert_eq!(data.send_due(), []);
        assert_eq!(
            data.scheduled(second.expect("it")).map(|it| it.at),
            Some(at.plus_minutes(30))
        );
    }

    #[test]
    fn it_can_change_until_it_is_sent() {
        let mut data = quiet();
        let at = later(&data, 60);
        let id = data
            .schedule(SendPlace::chat(LAUNCH), "satu", at)
            .expect("it");
        assert_eq!(data.edit_scheduled(id, "dua").as_deref(), Some("satu"));
        assert!(data.edit_scheduled(id, " ").is_none());
        let past = data.now();
        assert!(data.move_scheduled(id, past).is_none());
        assert_eq!(data.move_scheduled(id, at.plus_minutes(5)), Some(at));
        let sent = data.send_scheduled(id).expect("sent");
        assert_eq!(&*data.message_at(sent).expect("it").body, "dua");
        assert!(data.scheduled(id).is_none() && data.send_scheduled(id).is_none());
    }

    #[test]
    fn cancelled_ones_return_in_any_order() {
        let mut data = quiet();
        let place = SendPlace::chat(LAUNCH);
        let at = later(&data, 60);
        let ids = ["a", "b", "c"].map(|text| data.schedule(place, text, at).expect("it"));
        let gone = ids.map(|id| data.cancel_scheduled(id).expect("it"));
        assert_eq!(data.all_scheduled(), Vec::<&Scheduled>::new());
        for ix in [1, 0, 2] {
            assert!(data.restore_scheduled(gone[ix].clone()));
        }
        assert!(!data.restore_scheduled(gone[0].clone()));
        let order: Vec<_> = data.all_scheduled().iter().map(|it| it.id).collect();
        assert_eq!(order, ids);
    }

    #[test]
    fn what_has_nowhere_to_go_waits() {
        let mut data = quiet();
        let parent = data.post(LAUNCH, "Induk").expect("a message");
        let place = SendPlace::thread(LAUNCH, parent);
        let at = later(&data, 60);
        let reply = data.schedule(place, "Balasan", at).expect("it");
        let path = MessagePath::in_chat(LAUNCH, parent);
        let deleted = data.delete_message(path).expect("deleted");
        assert_eq!(data.all_scheduled(), Vec::<&Scheduled>::new());
        go_to(&mut data, at);
        assert_eq!(data.send_due(), []);
        data.restore_message(&deleted);
        assert_eq!(data.scheduled_for(place).len(), 1);
        let sent = data.send_due();
        assert_eq!(sent.first().map(|it| it.parent), Some(Some(parent)));
        assert!(data.scheduled(reply).is_none());

        let at = later(&data, 60);
        let id = data
            .schedule(SendPlace::chat(LAUNCH), "Tertahan", at)
            .expect("it");
        data.conversation_mut(LAUNCH).expect("a chat").is_archived = true;
        go_to(&mut data, at);
        assert_eq!(data.send_due(), []);
        let stuck = data.scheduled(id).expect("it waits");
        assert!(data.is_stuck(stuck));
    }
}
