//! What someone chose on the pages, the same in every window.

use gpui_kit::{App, Context, Window};
use inupm_domain::{ChatTab, ConversationId};
use inupm_ui::{Chosen, code_of, value_of};

use super::{RECENT, places_of};
use crate::shell::{Place, Shell, session::Kept};

const SIDES: [(&str, ChatTab); 4] = [
    ("messages", ChatTab::Messages),
    ("tasks", ChatTab::Tasks),
    ("files", ChatTab::Files),
    ("docs", ChatTab::Docs),
];

impl Shell {
    /// Everything on screen, with the sides behind it.
    pub(super) fn places_here(&self) -> Vec<Place> {
        let beside = self.beside().map(Place::Conversation);
        let places = std::iter::once(self.place).chain(beside);
        places.flat_map(places_of).collect()
    }

    /// The side of a conversation that this window shows. Another window can
    /// have turned to another one since.
    pub(in crate::shell) fn side_of(&self, id: ConversationId, cx: &App) -> ChatTab {
        let own = self.pages.chat_tabs.get(&id).copied();
        own.unwrap_or_else(|| self.workspace.read(cx).chat_tab(id))
    }

    /// The side that this window shows while the workspace, which all windows
    /// share, knows another one.
    fn own_side(&self, id: ConversationId, cx: &App) -> Chosen {
        let mut chosen = Chosen::default();
        let side = self.side_of(id, cx);
        // Also below the office.
        let is_open = self.place == Place::Conversation(id) || self.waits_beside() == Some(id);
        if is_open
            && side != self.workspace.read(cx).chat_tab(id)
            && let Some(side) = code_of(&SIDES, &side)
        {
            chosen.add("side", side);
        }
        chosen
    }

    /// Takes the side that a conversation returns with, if there is one.
    pub(in crate::shell) fn take_side(&mut self, id: ConversationId, cx: &App) -> Option<ChatTab> {
        let chosen = self.take_chosen(Place::Conversation(id))?;
        let side = value_of(&SIDES, chosen.get("side")?)?;
        let data = self.workspace.read(cx);
        let chat = data.conversation(id)?;
        ChatTab::of(chat, data).find(|it| *it == side)
    }

    /// Forgets the sides of conversations that were not opened again. One of
    /// them would cover the messages that someone comes to see later.
    pub(in crate::shell) fn drop_sides(&mut self) {
        let pages = &mut self.returning.pages;
        pages.retain(|(place, _)| !matches!(place, Place::Conversation(_)));
    }

    fn take_chosen(&mut self, place: Place) -> Option<Chosen> {
        let mut waiting = self.returning.pages.iter();
        let ix = waiting.position(|(it, _)| *it == place)?;
        Some(self.returning.pages.remove(ix).1)
    }

    fn chosen_at(&self, place: Place, cx: &App) -> Chosen {
        let mut waiting = self.returning.pages.iter();
        if let Some((_, chosen)) = waiting.find(|(it, _)| *it == place) {
            return chosen.clone();
        }
        if let Place::Conversation(id) = place {
            return self.own_side(id, cx);
        }
        self.page(place).map_or_default(|page| page.chosen(cx))
    }

    /// Every page that looks different from a new one.
    pub(in crate::shell) fn recent_pages(&self, cx: &App) -> Vec<(Place, Chosen)> {
        let waiting = self.returning.pages.iter().map(|(place, _)| *place);
        self.recent_places(waiting, cx)
            .map(|place| (place, self.chosen_at(place, cx)))
            .filter(|(_, chosen)| !chosen.is_empty())
            .take(RECENT)
            .collect()
    }

    /// How the pages of an extra window look. Its own place says for itself
    /// where it is scrolled to.
    pub(in crate::shell) fn kept(&self, own: Place, cx: &App) -> Kept {
        let mut sights = self.recent_sights(cx);
        sights.retain(|(place, _)| *place != own);
        Kept {
            looks: self.recent_looks(cx),
            pages: self.recent_pages(cx),
            sights,
        }
    }

    /// Makes the pages on screen look as they did before the application
    /// ended, once for each.
    pub(in crate::shell) fn dress(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for place in self.places_here() {
            if self.page(place).is_none() {
                continue;
            }
            if let Some(chosen) = self.take_chosen(place)
                && let Some(page) = self.page(place)
            {
                page.choose_again(&chosen, window, cx);
            }
        }
    }
}
