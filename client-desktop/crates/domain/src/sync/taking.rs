//! What this device kept for itself until a server could keep it, once. See
//! `backend/docs/ARCHITECTURE.md`, section 61.

use inupm_protocol as wire;
use wire::{Capability, Command, Kept, KeptSection, limits};

use super::{Replica, convert_own};
use crate::{SectionId, Shelf, ViewId, Workspace, clock::real_time, shared_drafts::DraftMark};

/// Whatever the device made for itself alone counts from 1 on. No other ID is
/// this low.
const FIRST_SHARED: u64 = 1 << 20;

impl Replica {
    /// Hands over what is on the screen, as soon as the server can keep all of
    /// it. Until the answer came, the screen has both. Call when nothing on the
    /// screen is news to the copy. Tells whether it did.
    pub(super) fn take_over(&mut self, screen: &mut Workspace) -> bool {
        let needed = [
            Capability::OwnSidebar,
            Capability::SavedViews,
            Capability::Quiet,
        ];
        let is_ready = needed.iter().all(|it| self.capabilities.contains(it));
        if self.taken_over || !is_ready || self.needs_snapshot() || !self.has_content() {
            return false;
        }
        self.taken_over = true;
        self.revision += 1;
        name_anew(screen);
        for draft in &screen.drafts {
            let mut marks = screen.draft_marks.iter_mut();
            if let Some(mark) = marks.find(|it| it.place == draft.place) {
                mark.is_due = true;
            } else {
                let at = draft.at.real(screen.utc_offset).unix_millis();
                screen.draft_marks.push(DraftMark {
                    place: draft.place,
                    since: at,
                    written: at,
                    is_due: true,
                    is_refused: false,
                    over: None,
                });
            }
        }
        let made = real_time();
        for kept in pieces(kept_by(screen)) {
            self.queue_up(vec![Command::TakeOver(kept)], Vec::new(), made);
        }
        if let Some(link) = &screen.link {
            self.mint = link.mint;
        }
        self.rebuild();
        self.show(screen);
        // Only now the drafts belong to all devices.
        self.look(screen);
        self.show(screen);
        true
    }
}

/// Gives sections and views names that no other device gives.
fn name_anew(screen: &mut Workspace) {
    for ix in 0..screen.sections.len() {
        let from = screen.sections[ix].id;
        let Some(to) = Some(from)
            .filter(|it| it.0 < FIRST_SHARED)
            .and_then(|_| screen.mint_id())
            .map(SectionId)
        else {
            continue;
        };
        screen.sections[ix].id = to;
        for chat in &mut screen.conversations {
            if chat.mine.section == Some(from) {
                chat.mine.section = Some(to);
            }
        }
        let arrangement = &mut screen.arrangement;
        let orders = arrangement.orders.iter_mut().map(|(shelf, _)| shelf);
        for shelf in orders.chain(&mut arrangement.folded) {
            if *shelf == Shelf::Section(from) {
                *shelf = Shelf::Section(to);
            }
        }
    }
    for ix in 0..screen.setup.views.items.len() {
        if screen.setup.views.items[ix].id.0 < FIRST_SHARED
            && let Some(id) = screen.mint_id()
        {
            screen.setup.views.items[ix].id = ViewId(id);
        }
    }
}

fn kept_by(screen: &Workspace) -> Kept {
    let sections = screen.sections.iter().filter_map(|it| {
        Some(KeptSection {
            id: it.id.on_wire()?,
            name: it.name.to_string(),
        })
    });
    let choices = screen.conversations.iter().filter_map(|chat| {
        let choice = wire::ChatChoice {
            conversation: chat.id.on_wire()?,
            is_starred: chat.mine.is_starred,
            section: chat.mine.section.and_then(crate::SectionId::on_wire),
            attention: convert_own::wire_attention(chat.attention),
            muted_until: chat.muted_until.map(|it| it.real(screen.utc_offset)),
        };
        let says_something = choice.is_starred
            || choice.section.is_some()
            || choice.attention != wire::Attention::All
            || choice.muted_until.is_some();
        says_something.then_some(choice)
    });
    let views = screen.setup.views.items.iter().filter(|it| !it.is_gone);
    let views = views.filter_map(|it| {
        Some(wire::SavedView {
            id: it.id.on_wire()?,
            place: convert_own::wire_view_place(it.scope)?,
            name: it.name.to_string(),
            setup: it.setup.to_line(),
        })
    });
    let arrangement = &screen.arrangement;
    let rows = arrangement.rows.iter().filter_map(|it| it.on_wire());
    let orders = arrangement.orders.iter().filter_map(|(shelf, order)| {
        let order = convert_own::wire_row_order(*order);
        let shelf = convert_own::wire_shelf(*shelf).filter(|_| order != wire::RowOrder::Manual);
        Some(wire::ShelfOrder {
            shelf: shelf?,
            order,
        })
    });
    let quiet = &screen.quiet;
    Kept {
        sections: sections.collect(),
        choices: choices.collect(),
        views: views.collect(),
        settings: wire::Settings {
            keywords: quiet.keywords.iter().map(ToString::to_string).collect(),
            quiet_until: None,
            quiet_hours: quiet.hours.and_then(convert_own::wire_quiet_hours),
            skipped_until: quiet.skipped.map(|it| it.real(screen.utc_offset)),
            rows: rows.take(limits::ROWS).collect(),
            orders: orders.collect(),
        },
    }
}

/// The first one has everything that the others need.
fn pieces(kept: Kept) -> Vec<Kept> {
    let Kept {
        sections,
        mut choices,
        mut views,
        settings,
    } = kept;
    let mut first = Kept {
        sections,
        settings,
        ..Kept::default()
    };
    let mut all = Vec::new();
    loop {
        first.choices = choices
            .drain(..choices.len().min(limits::KEPT_CHOICES))
            .collect();
        first.views = views.drain(..views.len().min(limits::KEPT_VIEWS)).collect();
        if first == Kept::default() {
            return all;
        }
        all.push(std::mem::take(&mut first));
    }
}
