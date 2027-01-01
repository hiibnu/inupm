//! Puts the inbox on the screen: the items that are here, and for each list
//! the numbers of the server with what the queue does to them.

use std::cmp::Reverse;

use inupm_protocol as wire;
use wire::{Capability, InboxFilter, InboxItem, limits};

use super::{
    convert_own,
    inbox::{LISTS, Row, count_in, place_in},
    rules,
    view::View,
    write::{Here, put},
};
use crate::{InboxList, InboxPart, RuleNews, Window, Workspace, inbox_window::InboxWindow};

impl From<InboxList> for InboxFilter {
    fn from(list: InboxList) -> Self {
        match list {
            InboxList::All => Self::All,
            InboxList::Mentions => Self::Mentions,
            InboxList::Tasks => Self::Tasks,
            InboxList::Later => Self::Later,
        }
    }
}

pub(super) fn write_inbox(screen: &mut Workspace, view: &View, here: &Here<'_>) -> bool {
    if !screen.is_on_server() || !screen.offers(Capability::Inbox) {
        return put(&mut screen.windows.inbox, None);
    }
    let now = Some(screen.now().real(screen.utc_offset));
    let is_shown = |item: &InboxItem| view.has_source(item);
    let items = view.inbox.items.values().filter(|it| is_shown(it));
    let mut items: Vec<_> = items.collect();
    items.sort_unstable_by_key(|it| Reverse(place_in(InboxFilter::All, it)));
    let told = items.iter().filter_map(|it| match it.source {
        wire::InboxSource::Rule { run, subject, .. } => {
            let told = RuleNews {
                text: it.text.as_str().into(),
                subject: rules::subject(subject, screen.utc_offset),
            };
            Some((run.into(), told))
        }
        _ => None,
    });
    let told = told.collect();
    let items = items.into_iter();
    let items = items.filter_map(|it| convert_own::inbox_item(it, screen.utc_offset));
    let mut is_changed = put(&mut screen.inbox, items.collect());

    let there = &view.inbox_there;
    let parts = LISTS.map(|list| {
        let rows = view.inbox.rows(list, now, is_shown);
        let before = there.rows(list, None, |_| true);
        let unread = |rows: &[Row<'_>]| rows.iter().filter(|it| it.is_unread).count();
        let told = there.counts.map(|it| count_in(it, list));
        let end = there.end(list);
        InboxPart {
            rows: told.map_or(rows.len(), |it| moved(it.rows, before.len(), rows.len())),
            unread: told.map_or(unread(&rows), |it| {
                moved(it.unread, unread(&before), unread(&rows))
            }),
            here: rows
                .iter()
                .filter(|it| there.is_here(list, it.place))
                .count(),
            is_known: end.is_some(),
            window: Window {
                is_start: true,
                is_end: end.is_some_and(|it| it.next.is_none()),
                is_loading: here.loading.inbox.contains(&list),
            },
        }
    });
    let was = there.mentions(None, |_| true);
    let is = view.inbox.mentions(now, is_shown);
    let mentions = view.chats.iter().map(|(id, chat)| {
        let count = |of: &std::collections::HashMap<_, u32>| {
            of.get(&chat.about.id)
                .map_or(0, |it| usize::try_from(*it).unwrap_or(usize::MAX))
        };
        // What is not here can only be read all at once.
        let told = usize::try_from(chat.mentions).unwrap_or(usize::MAX);
        let elsewhere = told.saturating_sub(count(&was));
        let elsewhere = if chat.has_read_mentions { 0 } else { elsewhere };
        (*id, elsewhere + count(&is))
    });
    let mentions = mentions.filter(|(_, count)| *count > 0).collect();
    is_changed |= put(
        &mut screen.windows.inbox,
        Some(InboxWindow {
            parts,
            mentions,
            told,
        }),
    );
    is_changed
}

/// A number of the server after what this device did to those that are here.
/// One that stopped counting stays as it is.
fn moved(told: u32, before: usize, now: usize) -> usize {
    let number = usize::try_from(told).unwrap_or(usize::MAX);
    if told >= limits::COUNTED {
        return number;
    }
    (number + now).saturating_sub(before)
}
