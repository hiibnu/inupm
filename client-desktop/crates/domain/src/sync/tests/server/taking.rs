//! What a device kept for itself until this server came, section 61.

use inupm_protocol::{ChatChoice, Kept as Handed};

use super::{own::is_nothing, *};

impl Data {
    /// Passes over whatever does not fit, and never refuses.
    pub(super) fn take_over(&mut self, by: MemberId, kept: &Handed) {
        for section in &kept.sections {
            _ = self.make_section(by, section.id, &section.name);
        }
        for choice in &kept.choices {
            let known = self.own.choices.get(&(by, choice.conversation));
            if known.is_some_and(|it| !is_nothing(it)) {
                continue;
            }
            let section = choice
                .section
                .and_then(|it| self.living_section(by, it).ok());
            _ = self.choose(by, choice.conversation, |it| {
                *it = ChatChoice { section, ..*choice };
            });
        }
        for view in &kept.views {
            let mut own = self
                .own
                .views
                .values()
                .filter(|it| it.of == by && !it.is_deleted);
            let is_there = own.any(|it| {
                (&it.it.place, &it.it.name, &it.it.setup) == (&view.place, &view.name, &view.setup)
            });
            if !is_there {
                _ = self.save_view(by, view);
            }
        }
        let orders = kept.settings.orders.iter().filter_map(|it| {
            let mut order = *it;
            if let wire::Shelf::Section { id } = it.shelf {
                let id = self.living_section(by, id).ok()?;
                order.shelf = wire::Shelf::Section { id };
            }
            Some(order)
        });
        let orders: Vec<_> = orders.collect();
        let rows = kept.settings.rows.iter().copied().filter(|id| {
            self.chats.contains_key(id) && self.sees(by, Scope::Conversation { id: *id })
        });
        let rows: Vec<_> = rows.collect();
        let settings = self.own.settings.entry(by).or_default();
        for word in &kept.settings.keywords {
            let is_new = !settings.keywords.contains(word);
            if is_new && settings.keywords.len() < limits::KEYWORDS {
                settings.keywords.push(word.clone());
            }
        }
        if settings.rows.is_empty() {
            settings.rows = rows;
        }
        if settings.orders.is_empty() {
            settings.orders = orders;
        }
        if settings.quiet_hours.is_none() {
            settings.quiet_hours = kept.settings.quiet_hours;
        }
        self.note_own(by, RecordKey::Settings);
    }
}
