//! The inbox where a server keeps it: only a part of it is here, the numbers
//! are those of the server, and whatever someone does with it is asked for. On
//! this computer alone everything is here.

use std::{collections::HashMap, sync::Arc};

use inupm_protocol::{Capability, Command, InboxSubject as Subject, Position, Seq, limits};

use crate::{
    ApprovalId, Arrival, Attention, ConversationId, DocId, Effect, GoalId, InboxGroup, InboxId,
    InboxItem, InboxReason, InboxSource, MessageId, Moment, OnScreen, Outcome, RuleId, RuleSubject,
    RunId, TalkPlace, TaskId, Window, Workspace, windows::Want,
};

/// The lists that the inbox can be read in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum InboxList {
    #[default]
    All,
    Mentions,
    /// Everything about tasks: given, due, late, or talked about.
    Tasks,
    /// What was put off and did not return yet.
    Later,
}

impl InboxList {
    pub const ALL: [Self; 4] = [Self::All, Self::Mentions, Self::Tasks, Self::Later];
}

/// What is known of one list, counted in rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InboxPart {
    pub rows: usize,
    pub unread: usize,
    /// How many of them are here, from the first one on.
    pub here: usize,
    /// Whether the beginning came at all.
    pub is_known: bool,
    pub window: Window,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InboxWindow {
    /// In the order of [`InboxList::ALL`].
    pub parts: [InboxPart; 4],
    /// Unread ones in the timeline of a conversation, muted or not.
    pub mentions: HashMap<ConversationId, usize>,
    /// What the items say that a rule told.
    pub told: HashMap<RunId, RuleNews>,
}

/// What a rule told someone in one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleNews {
    /// Several texts stand below each other.
    pub text: Arc<str>,
    /// What set the rule off, unless this version does not know it.
    pub subject: Option<RuleSubject>,
}

/// How to say what a server told. Never stored: whatever nobody heard of is
/// still in the inbox.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Telling {
    /// It came while this device was not connected, or was held back.
    is_late: bool,
    /// So much came that only the number counts.
    is_missed: bool,
    /// What was opened last that may have more in the inbox than is here.
    opened: Option<Subject>,
}

impl Workspace {
    /// Whether a server keeps the inbox.
    pub(crate) fn has_shared_inbox(&self) -> bool {
        self.is_on_server() && self.offers(Capability::Inbox)
    }

    /// The rows of a list that are here.
    pub fn inbox_list(&self, list: InboxList) -> Vec<InboxGroup> {
        let mut rows = match list {
            InboxList::All => self.inbox_rows(|_| true),
            InboxList::Mentions => self.inbox_rows(|item| item.reason == InboxReason::Mention),
            InboxList::Tasks => self.inbox_rows(|item| item.source.task().is_some()),
            InboxList::Later => self.snoozed_rows(),
        };
        if self.is_on_server() {
            rows.truncate(self.inbox_part(list).here);
        }
        rows
    }

    pub fn inbox_part(&self, list: InboxList) -> InboxPart {
        if !self.is_on_server() {
            let rows = self.inbox_list(list);
            return InboxPart {
                rows: rows.len(),
                unread: rows.iter().filter(|it| it.is_unread).count(),
                here: rows.len(),
                is_known: true,
                window: Window::WHOLE,
            };
        }
        let known = self.windows.inbox.as_ref();
        let ix = InboxList::ALL.iter().position(|it| *it == list);
        let part = known.zip(ix).and_then(|(it, ix)| it.parts.get(ix).copied());
        part.unwrap_or(InboxPart {
            rows: 0,
            unread: 0,
            here: 0,
            is_known: false,
            window: Window {
                is_start: true,
                ..Window::default()
            },
        })
    }

    /// Asks for the rows after those that are here.
    pub fn load_more_inbox(&mut self, list: InboxList) -> bool {
        let part = self.inbox_part(list);
        let has_more = part.is_known && !part.window.is_end && !part.window.is_loading;
        has_more && self.want(Want::MoreInbox(list))
    }

    /// What the server counted, or nothing where none does.
    pub(crate) fn told_mentions(&self, chat: ConversationId) -> Option<usize> {
        let known = self.windows.inbox.as_ref()?;
        let is_silent = self
            .conversation(chat)
            .is_some_and(|it| it.attention() == Attention::Nothing);
        let count = known.mentions.get(&chat).filter(|_| !is_silent);
        // The server counts them for a muted conversation as well.
        let muted = self.missed_calls(chat).filter(|it| self.is_muted(it));
        Some(count.map_or(0, |it| it.saturating_sub(muted.count())))
    }

    /// What a rule told this person in a run, for an item of the inbox. Without
    /// the run itself, which a server hands out only for the page of a rule.
    pub fn told_by_rule(&self, run: RunId) -> Option<RuleNews> {
        if self.is_on_server() {
            return self.windows.inbox.as_ref()?.told.get(&run).cloned();
        }
        let run = self.rule_run(run)?;
        let Outcome::Did(effects) = &run.outcome else {
            return None;
        };
        let told = effects.iter().filter_map(|it| match it {
            Ok(Effect::Told { who, text }) if *who == self.me => Some(&**text),
            _ => None,
        });
        let told: Vec<_> = told.collect();
        Some(RuleNews {
            text: told.join("\n").into(),
            subject: Some(run.subject),
        })
    }

    // What someone does

    fn wish_in_pieces(&mut self, ids: &[InboxId], command: impl Fn(Vec<Id>) -> Command) {
        let ids: Vec<_> = ids.iter().filter_map(|it| it.on_wire()).collect();
        for ids in ids.chunks(limits::INBOX_ITEMS) {
            // Without a server there is no way, and nobody to ask.
            self.wish(command(ids.to_vec()));
        }
    }

    pub(crate) fn wish_read(&mut self, ids: &[InboxId], is_read: bool) {
        if self.has_shared_inbox() {
            self.wish_in_pieces(ids, |items| Command::MarkInbox {
                items,
                is_read,
                up_to: NOW,
            });
        }
    }

    pub(crate) fn wish_cleared(&mut self, ids: &[InboxId], is_cleared: bool) {
        if self.has_shared_inbox() {
            self.wish_in_pieces(ids, |items| Command::ClearInbox {
                items,
                is_cleared,
                up_to: NOW,
            });
        }
    }

    pub(crate) fn wish_put_off(&mut self, ids: &[InboxId], until: Option<Moment>) {
        if self.has_shared_inbox() {
            let until = until.map(|it| it.real(self.utc_offset));
            self.wish_in_pieces(ids, |items| Command::PutOff {
                items,
                until,
                up_to: NOW,
            });
        }
    }

    /// Puts items back where they were.
    pub(crate) fn wish_restored(&mut self, before: &[InboxItem]) {
        let mut left: Vec<_> = before.iter().collect();
        while let Some(first) = left.first() {
            let place = |it: &InboxItem| it.later.or(it.shown);
            let until = place(first);
            let same = left.extract_if(.., |it| place(it) == until);
            let same: Vec<_> = same.map(|it| it.id).collect();
            self.wish_put_off(&same, until);
        }
        for is_read in [true, false] {
            let same = before.iter().filter(|it| it.is_read == is_read);
            let same: Vec<_> = same.map(|it| it.id).collect();
            self.wish_read(&same, is_read);
        }
    }

    pub(crate) fn opens_task(&mut self, id: TaskId) -> Option<Subject> {
        let task = id.on_wire().filter(|_| self.has_shared_inbox())?;
        self.may_have_more(Subject::Task { task })
    }

    pub(crate) fn opens_thread(&mut self, id: MessageId) -> Option<Subject> {
        let message = id.on_wire().filter(|_| self.has_shared_inbox())?;
        self.may_have_more(Subject::Thread { message })
    }

    pub(crate) fn opens_approval(&mut self, id: ApprovalId) -> Option<Subject> {
        let approval = id.on_wire().filter(|_| self.has_shared_inbox())?;
        self.may_have_more(Subject::Approval { approval })
    }

    pub(crate) fn opens_doc(&mut self, id: DocId) -> Option<Subject> {
        let doc = id.on_wire().filter(|_| self.has_shared_inbox())?;
        self.may_have_more(Subject::Doc { doc })
    }

    pub(crate) fn opens_goal(&mut self, id: GoalId) -> Option<Subject> {
        let goal = id.on_wire().filter(|_| self.has_shared_inbox())?;
        self.may_have_more(Subject::Goal { goal })
    }

    pub(crate) fn opens_rule(&mut self, id: RuleId) -> Option<Subject> {
        let rule = id.on_wire().filter(|_| self.has_shared_inbox())?;
        self.may_have_more(Subject::Rule { rule })
    }

    /// Hands a subject back if there may be unread items of it that are not
    /// here. Says it once, because views ask at every change.
    fn may_have_more(&mut self, about: Subject) -> Option<Subject> {
        let rows = self.inbox_rows(InboxItem::is_unread);
        let part = self.inbox_part(InboxList::All);
        let is_other = self.windows.telling.opened != Some(about);
        self.windows.telling.opened = Some(about);
        (is_other && (!part.is_known || part.unread > rows.len())).then_some(about)
    }

    /// Reads everything about something, as a whole and not item by item.
    pub(crate) fn wish_opened(&mut self, about: Subject) {
        self.wish(Command::ReadInbox { about, up_to: NOW });
    }

    /// Someone can be called in a message that they saw before. Then nothing
    /// else says that they read it.
    pub(crate) fn wish_mentions_read(&mut self, chat: ConversationId) {
        let known = self.windows.inbox.as_mut();
        let called = known.and_then(|it| it.mentions.remove(&chat));
        if let Some(conversation) = chat.on_wire().filter(|_| called.is_some()) {
            self.wish(Command::MarkRead {
                conversation,
                seen: Position(0),
            });
        }
    }

    // Notices

    /// Takes in what a server told since this device heard of it last.
    pub(crate) fn hear_news(&mut self, news: Vec<Arrival>, is_late: bool, is_missed: bool) {
        for news in news {
            self.note_fresh(&news);
            if !self.is_kept_quiet(&news) {
                self.arrive(news);
            }
        }
        let telling = &mut self.windows.telling;
        telling.is_late |= is_late;
        telling.is_missed |= is_missed;
    }

    /// Whoever looks at the panel has read it, see `see_fresh`.
    /// shortcut: two windows with a panel each, and news for both in one
    /// delivery: one stays unread until it is opened again, until that matters.
    fn note_fresh(&mut self, news: &Arrival) {
        let mut line = None;
        let (place, look) = match news.source {
            // The conversation itself has nothing unread then.
            InboxSource::Message { chat, message, .. }
                if news.reason == Some(InboxReason::MissedCall) =>
            {
                line = Some(message);
                (TalkPlace::Chat(chat), OnScreen::Chat(chat))
            }
            InboxSource::Message {
                chat,
                parent: Some(parent),
                ..
            } => (
                TalkPlace::Thread(chat, parent),
                OnScreen::Thread(chat, parent),
            ),
            InboxSource::Task(task) | InboxSource::Comment(task, _) => {
                (TalkPlace::Task(task), OnScreen::Task(task))
            }
            _ => return,
        };
        if self.windows.looks.contains(&look) {
            self.company.fresh = Some((place, line));
        }
    }

    fn is_kept_quiet(&self, news: &Arrival) -> bool {
        if let Some(reason) = news.reason {
            return self.is_silent(reason, news.source);
        }
        let path = news.source.path();
        let chat = path.and_then(|it| self.conversation(it.chat));
        chat.is_none_or(|chat| chat.attention() != Attention::All)
    }

    /// What was held back is told in one go.
    pub(crate) fn note_late(&mut self) {
        self.windows.telling.is_late |= self.is_on_server();
    }

    pub(crate) fn has_missed(&self) -> bool {
        self.windows.telling.is_missed && self.quiet_until(self.me).is_none()
    }

    /// How to tell what [`Workspace::take_arrivals`] hands over, once.
    pub fn take_manner(&mut self) -> Manner {
        let is_missed = self.has_missed();
        let telling = &mut self.windows.telling;
        let is_late = std::mem::take(&mut telling.is_late);
        if is_missed {
            telling.is_missed = false;
            Manner::OnlyCount
        } else if !self.is_on_server() {
            Manner::AtMost(2)
        } else if is_late {
            Manner::AtMost(1)
        } else {
            Manner::AtMost(3)
        }
    }

    /// See [`Workspace::is_muted`].
    pub(crate) fn is_silent(&self, reason: InboxReason, source: InboxSource) -> bool {
        if reason == InboxReason::Reaction {
            return true;
        }
        let chat = source.path().and_then(|it| self.conversation(it.chat));
        chat.is_some_and(|chat| match chat.attention() {
            Attention::All => false,
            Attention::Mentions => reason != InboxReason::Mention,
            Attention::Nothing => true,
        })
    }
}

/// How many notices something deserves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manner {
    /// One for each, unless there are more. Those are told as one.
    AtMost(usize),
    /// Only how much waits in the inbox.
    OnlyCount,
}

type Id = inupm_protocol::InboxItemId;

/// Stands for the cursor of the copy, which fills it in when it takes the wish.
const NOW: Seq = Seq(0);
