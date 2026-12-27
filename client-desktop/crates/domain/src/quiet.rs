//! What keeps notices away: how much a conversation may say, the words that
//! count as a mention, and the times when nobody should be disturbed.

use crate::codec::stored;
use std::sync::Arc;

use inupm_protocol::limits;

use crate::{Arrival, Conversation, ConversationId, MemberId, Moment, Weekdays, Workspace};

const DAY: u32 = 24 * 60;
/// Longer words are no words.
const LONGEST_KEYWORD: usize = 40;

/// What a conversation may tell the current member about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Attention {
    #[default]
    All,
    Mentions,
    Nothing,
}

impl Attention {
    pub const ALL: [Self; 3] = [Self::All, Self::Mentions, Self::Nothing];
}

/// The same hours on some days of the week, in minutes of the day. They end on
/// the next day if `to` is not after `from`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuietHours {
    pub days: Weekdays,
    pub from: u32,
    pub to: u32,
}

impl QuietHours {
    /// From the evening until the next morning, on every day of work.
    pub fn after_work() -> Option<Self> {
        Some(Self {
            days: Weekdays::new(0..5)?,
            from: 18 * 60,
            to: 7 * 60,
        })
    }

    fn length(self) -> u32 {
        if self.to > self.from {
            self.to - self.from
        } else {
            self.to + DAY - self.from
        }
    }

    /// The hours that begin on a day, if there are any.
    fn on(self, day: u32) -> Option<(Moment, Moment)> {
        let start = Moment::new(day, 0, 0).plus_minutes(self.from);
        let is_chosen = self.days.contains(start.weekday());
        is_chosen.then(|| (start, start.plus_minutes(self.length())))
    }

    /// When the hours that cover a moment end.
    pub fn end_at(self, now: Moment) -> Option<Moment> {
        let days = now.day().saturating_sub(1)..=now.day();
        let hours = days.filter_map(|day| self.on(day));
        let hours = hours.filter(|(from, to)| *from <= now && now < *to);
        hours.map(|(_, to)| to).max()
    }

    /// When they begin next.
    fn next_start(self, now: Moment) -> Option<Moment> {
        let mut days = now.day()..=now.day() + 7;
        days.find_map(|day| self.on(day).map(|it| it.0).filter(|from| *from > now))
    }
}

/// Everything the current member set about being left alone.
#[derive(Clone, Debug, Default)]
pub(crate) struct Quiet {
    pub hours: Option<QuietHours>,
    /// Someone ended the hours of today early, which counts until then.
    pub skipped: Option<Moment>,
    pub keywords: Vec<Arc<str>>,
    /// What arrived in the meantime.
    pub held: Vec<Arrival>,
    /// The last time someone looked at the clock.
    pub looked: Option<Moment>,
}

/// Whether a text has a word, or a few in a row, whatever their capitals.
pub(crate) fn has_word(text: &str, word: &str) -> bool {
    let (text, word) = (text.to_lowercase(), word.to_lowercase());
    text.match_indices(&word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

impl Conversation {
    /// What it may say now. A conversation that is muted for a while still
    /// tells about mentions.
    pub fn attention(&self) -> Attention {
        if self.muted_until.is_some() && self.attention == Attention::All {
            Attention::Mentions
        } else {
            self.attention
        }
    }

    pub fn is_muted(&self) -> bool {
        self.attention() != Attention::All
    }

    /// When it may speak again, if it is muted for a while.
    pub fn muted_until(&self) -> Option<Moment> {
        self.muted_until
    }
}

impl Workspace {
    // Conversations

    /// Says for good what a conversation may tell about.
    pub fn set_attention(&mut self, id: ConversationId, to: Attention) -> bool {
        self.conversation_mut(id).is_some_and(|chat| {
            let is_changed = chat.attention != to || chat.muted_until.is_some();
            (chat.attention, chat.muted_until) = (to, None);
            is_changed
        })
    }

    /// A muted conversation only reports mentions.
    pub fn set_muted(&mut self, id: ConversationId, is_muted: bool) {
        let to = if is_muted {
            Attention::Mentions
        } else {
            Attention::All
        };
        self.set_attention(id, to);
    }

    /// Mutes a conversation until a time that is still to come.
    pub fn mute_until(&mut self, id: ConversationId, until: Moment) -> bool {
        let is_ahead = until > self.now();
        let chat = self.conversation_mut(id).filter(|_| is_ahead);
        chat.is_some_and(|chat| {
            chat.muted_until = Some(until);
            true
        })
    }

    // Words

    pub fn keywords(&self) -> &[Arc<str>] {
        &self.quiet.keywords
    }

    /// Lets a word or a few count as a mention. Blank, very long, and known
    /// ones change nothing.
    pub fn add_keyword(&mut self, typed: &str) -> bool {
        let word = typed.split_whitespace().collect::<Vec<_>>().join(" ");
        let is_same = |it: &Arc<str>| it.to_lowercase() == word.to_lowercase();
        if !word.contains(char::is_alphanumeric)
            || word.chars().count() > LONGEST_KEYWORD
            || self.quiet.keywords.iter().any(is_same)
            || self.has_all_keywords()
        {
            return false;
        }
        self.quiet.keywords.push(word.into());
        true
    }

    /// Whether a server takes no more of them.
    pub fn has_all_keywords(&self) -> bool {
        self.is_on_server() && self.quiet.keywords.len() >= limits::KEYWORDS
    }

    /// Returns its place, so it can go back there.
    pub fn remove_keyword(&mut self, word: &str) -> Option<usize> {
        let ix = self.quiet.keywords.iter().position(|it| **it == *word)?;
        self.quiet.keywords.remove(ix);
        Some(ix)
    }

    /// Takes back [`Self::remove_keyword`].
    pub fn restore_keyword(&mut self, ix: usize, word: Arc<str>) -> bool {
        let is_full = self.has_all_keywords();
        let keywords = &mut self.quiet.keywords;
        let is_new = !keywords.contains(&word) && !is_full;
        if is_new {
            keywords.insert(ix.min(keywords.len()), word);
        }
        is_new
    }

    /// Whether a text has one of the keywords as whole words.
    pub(crate) fn has_keyword(&self, text: &str) -> bool {
        if self.quiet.keywords.is_empty() {
            return false;
        }
        self.quiet.keywords.iter().any(|word| has_word(text, word))
    }

    // Do not disturb

    /// Until when someone should not be disturbed, if that is now.
    pub fn quiet_until(&self, id: MemberId) -> Option<Moment> {
        let now = self.now();
        let chosen = self.member(id)?.quiet_until.filter(|until| *until > now);
        let hours = self.quiet.hours.filter(|_| id == self.me);
        let hours = hours.and_then(|hours| hours.end_at(now));
        let hours = hours.filter(|end| self.quiet.skipped.is_none_or(|skipped| skipped < *end));
        chosen.max(hours)
    }

    /// Whether someone should not be disturbed now. Until when is only known
    /// where [`Self::quiet_until`] says it.
    pub fn is_quiet(&self, id: MemberId) -> bool {
        self.member(id).is_some_and(|it| it.is_quiet) || self.quiet_until(id).is_some()
    }

    /// Asks everyone to leave the current member alone until a time.
    pub fn set_quiet(&mut self, until: Moment) {
        if until > self.now() {
            self.edit_me(|me| me.quiet_until = Some(until));
        }
    }

    /// Ends it now. The weekly hours that run at the moment end too, and begin
    /// again the next time.
    pub fn end_quiet(&mut self) -> bool {
        let Some(until) = self.quiet_until(self.me) else {
            return false;
        };
        let now = self.now();
        let hours = self.quiet.hours.and_then(|hours| hours.end_at(now));
        self.quiet.skipped = hours.or(self.quiet.skipped);
        self.edit_me(|me| me.quiet_until = None);
        self.release_held();
        until > now
    }

    pub fn quiet_hours(&self) -> Option<QuietHours> {
        self.quiet.hours
    }

    pub fn set_quiet_hours(&mut self, hours: Option<QuietHours>) -> bool {
        self.quiet.skipped = None;
        let is_changed = std::mem::replace(&mut self.quiet.hours, hours) != hours;
        self.release_held();
        is_changed
    }

    // Notices

    /// Notes something new. Nobody hears of it while they want to be left
    /// alone.
    pub(crate) fn arrive(&mut self, news: Arrival) {
        if self.quiet_until(self.me).is_some() {
            self.quiet.held.push(news);
        } else {
            self.arrivals.push(news);
        }
    }

    /// Hands over what to tell the current member about, each once. Leaves out
    /// what they found by themselves in the meantime.
    pub fn take_arrivals(&mut self) -> Vec<Arrival> {
        let mut news = std::mem::take(&mut self.arrivals);
        news.retain(|news| self.is_news(news));
        news
    }

    fn is_news(&self, news: &Arrival) -> bool {
        let Some(reason) = news.reason else {
            let chat = news.source.path().and_then(|it| self.conversation(it.chat));
            return chat.is_some_and(Conversation::is_unread);
        };
        let mut items = self.inbox();
        items.any(|it| it.is_unread() && (it.reason, it.source) == (reason, news.source))
    }

    /// Whether there is something to tell.
    pub fn has_arrivals(&self) -> bool {
        !self.arrivals.is_empty() || self.has_missed()
    }

    /// How much was held back so far.
    pub fn held_count(&self) -> usize {
        self.quiet.held.len()
    }

    pub(crate) fn release_held(&mut self) {
        if self.quiet_until(self.me).is_none() && !self.quiet.held.is_empty() {
            self.note_late();
            self.arrivals.append(&mut self.quiet.held);
        }
    }

    // Time

    /// Ends what is over, brings back what was put off, and says what is due.
    /// Call when the time from [`Self::next_wake`] has come.
    pub fn follow_clock(&mut self) {
        let now = self.now();
        for chat in &mut self.conversations {
            chat.muted_until = chat.muted_until.filter(|until| *until > now);
        }
        self.release_held();
        let last = self.quiet.looked.replace(now);
        // A server says itself what comes back.
        let last = last.filter(|_| !self.is_on_server());
        for news in last.map_or_default(|last| self.returned_since(last)) {
            self.arrive(news);
        }
        self.note_due();
        self.hear_clock();
    }

    /// Minutes until something ends, returns, or begins by itself.
    pub fn next_wake(&self) -> u32 {
        let now = self.now();
        let members = self.members.iter();
        let statuses = members.filter_map(|member| member.status.as_ref()?.until);
        let quiet = self.members.iter().filter_map(|member| member.quiet_until);
        let muted = self.conversations.iter().filter_map(|it| it.muted_until);
        let later = self.inbox.iter().filter(|item| !item.is_cleared);
        let later = later.filter_map(|item| item.later);
        let hours = self.quiet.hours;
        let hours = [
            hours.and_then(|hours| hours.end_at(now)),
            hours.and_then(|hours| hours.next_start(now)),
        ];
        let times = statuses
            .chain(quiet)
            .chain(muted)
            .chain(later)
            .chain(hours.into_iter().flatten())
            .chain(self.meeting_times())
            .chain(self.rule_times())
            // A running call shows how long it takes.
            .chain(self.my_call().map(|_| now.plus_minutes(1)))
            .chain([self.next_morning()]);
        let next = times.filter(|time| *time > now).min();
        next.map_or(DAY, |time| time.minutes_since(now))
    }
}

stored! {
    struct Quiet { hours, skipped, keywords, held, looked }
    struct QuietHours { days, from, to } if (|it| it.from < DAY && it.to < DAY)
}

stored! {
    enum Attention { All, Mentions, Nothing }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InboxReason, WorkClock, mock};

    const RANI: MemberId = MemberId(2);
    const LAUNCH: ConversationId = ConversationId(1);

    fn at(data: &mut Workspace, day: u32, hour: u32) {
        data.clock = WorkClock::starting_at(Moment::new(day, hour, 0));
        data.follow_clock();
    }

    fn arrivals(data: &mut Workspace) -> usize {
        data.take_arrivals().len()
    }

    #[test]
    fn a_conversation_says_as_much_as_it_may() {
        let mut data = mock::workspace();
        for (level, plain, called) in [
            (Attention::All, 1, 1),
            (Attention::Mentions, 0, 1),
            (Attention::Nothing, 0, 0),
        ] {
            data.set_attention(LAUNCH, level);
            data.say_by(LAUNCH, None, RANI, "Truk sudah datang.");
            assert_eq!(arrivals(&mut data), plain, "{level:?}");
            data.say_by(LAUNCH, None, RANI, "@Bima, truk sudah datang.");
            assert_eq!(arrivals(&mut data), called, "{level:?}");
        }
        assert_eq!(data.unread_mentions(LAUNCH), 0);
        data.set_attention(LAUNCH, Attention::All);
        assert_eq!(data.unread_mentions(LAUNCH), 3);
    }

    #[test]
    fn a_mute_ends_by_itself() {
        let mut data = mock::workspace();
        let muted = |data: &Workspace| {
            data.conversation(LAUNCH)
                .is_some_and(Conversation::is_muted)
        };
        assert!(!data.mute_until(LAUNCH, data.now()));
        assert!(data.mute_until(LAUNCH, Moment::new(mock::TODAY, 12, 0)));
        assert!(muted(&data));
        at(&mut data, mock::TODAY, 12);
        assert!(!muted(&data));
        data.set_attention(LAUNCH, Attention::Nothing);
        data.mute_until(LAUNCH, Moment::new(mock::TODAY, 13, 0));
        at(&mut data, mock::TODAY, 14);
        assert!(muted(&data));
        data.set_muted(LAUNCH, false);
        assert!(!muted(&data));
    }

    #[test]
    fn a_keyword_counts_as_a_mention_when_it_is_a_whole_word() {
        let mut data = mock::workspace();
        assert!(data.add_keyword("  truk   besar "));
        assert!(!data.add_keyword("Truk besar") && !data.add_keyword(" ? "));
        assert!(!data.add_keyword(&"a".repeat(41)));
        assert!(data.calls_me("Ada Truk besar di pintu 3"));
        assert!(!data.calls_me("Ada truk besarnya"));
        data.say_by(LAUNCH, None, RANI, "Truk besar sudah parkir.");
        let first = data.inbox().next().map(|item| item.reason);
        assert_eq!(first, Some(InboxReason::Mention));
        let ix = data.remove_keyword("truk besar").expect("it is there");
        assert!(!data.calls_me("Truk besar"));
        assert!(data.restore_keyword(ix, "truk besar".into()));
        assert!(!data.restore_keyword(ix, "truk besar".into()));
    }

    #[test]
    fn quiet_time_holds_news_back_until_it_ends() {
        let mut data = mock::workspace();
        let me = data.me();
        data.set_quiet(Moment::new(mock::TODAY, 12, 0));
        assert_eq!(data.quiet_until(me), Some(Moment::new(mock::TODAY, 12, 0)));
        data.mark_read(LAUNCH);
        data.say_by(LAUNCH, None, RANI, "@Bima, satu.");
        data.say_by(LAUNCH, None, RANI, "Dua.");
        assert_eq!((arrivals(&mut data), data.held_count()), (0, 2));
        at(&mut data, mock::TODAY, 12);
        assert_eq!((arrivals(&mut data), data.held_count()), (2, 0));

        // What was read in the meantime is no news.
        data.set_quiet(Moment::new(mock::TODAY, 13, 0));
        data.say_by(LAUNCH, None, RANI, "@Bima, tiga.");
        data.mark_read(LAUNCH);
        assert!(data.end_quiet() && !data.end_quiet());
        assert_eq!(arrivals(&mut data), 0);
    }

    #[test]
    fn weekly_hours_begin_and_end_and_can_be_left_early() {
        let mut data = mock::workspace();
        let me = data.me();
        data.set_quiet_hours(QuietHours::after_work());
        assert_eq!(data.quiet_until(me), None);
        at(&mut data, mock::TODAY, 18);
        // It is Friday, and the hours of Friday end on Saturday.
        let morning = Moment::new(mock::TODAY + 1, 7, 0);
        assert_eq!(data.quiet_until(me), Some(morning));
        assert_eq!(data.quiet_until(RANI), None);
        assert!(data.end_quiet());
        assert_eq!(data.quiet_until(me), None);
        at(&mut data, mock::TODAY + 1, 19);
        assert_eq!(data.quiet_until(me), None);
        at(&mut data, mock::TODAY + 3, 19);
        assert!(data.quiet_until(me).is_some());
        at(&mut data, mock::TODAY + 4, 6);
        assert_eq!(data.next_wake(), 60);
        data.set_quiet_hours(None);
        assert_eq!(data.quiet_until(me), None);
    }
}
