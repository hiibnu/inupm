//! The settings page, and what follows a changed preference.

use gpui_kit::{AppContext, Context, Entity, Focusable, Window};
use inupm_domain::Moment;
use inupm_settings::{About, Managers, Section, SettingsEvent, SettingsView, Span};
use inupm_tasks::TagManager;
use inupm_ui::Preferences;

use super::{Place, Shell, later::Waiting};
use crate::{
    custom_emoji::EmojiManager,
    data::DataManager,
    devices::DeviceManager,
    holidays::HolidayManager,
    panel::Panel,
    rooms::RoomManager,
    shortcuts::SHORTCUTS,
    startup::StartupManager,
    teams::TeamManager,
    update::{self, UpdateManager},
};

impl Shell {
    pub fn settings(&self) -> Option<&Entity<SettingsView>> {
        self.settings.as_ref()
    }

    /// Opens the settings, where they were left or at `section`.
    pub fn open_settings(
        &mut self,
        section: Option<Section>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(Place::Settings, window, cx);
        if let (Some(settings), Some(section)) = (&self.settings, section) {
            settings.update(cx, |settings, cx| settings.show(section, cx));
        }
    }

    pub(super) fn finish_settings(&self, cx: &mut Context<Self>) {
        if let Some(settings) = self
            .settings
            .as_ref()
            .filter(|_| self.place == Place::Settings)
        {
            settings.update(cx, SettingsView::finish);
        }
    }

    pub(super) fn ensure_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.restore_name(window, cx));
        } else {
            let workspace = self.workspace.clone();
            let about = About {
                version: update::version(),
                shortcuts: SHORTCUTS,
            };
            let shell = cx.weak_entity();
            let tags = cx.new(|cx| TagManager::new(workspace.clone(), window, cx));
            let managers = Managers {
                tags: tags.into(),
                teams: cx.new(|cx| TeamManager::new(workspace.clone(), cx)).into(),
                rooms: cx.new(|cx| RoomManager::new(workspace.clone(), cx)).into(),
                holidays: cx
                    .new(|cx| HolidayManager::new(workspace.clone(), cx))
                    .into(),
                emoji: cx
                    .new(|cx| EmojiManager::new(workspace.clone(), window, cx))
                    .into(),
                devices: cx
                    .new(|cx| DeviceManager::new(workspace.clone(), cx))
                    .into(),
                startup: StartupManager::view(window, cx),
                updates: UpdateManager::view(cx),
                data: cx
                    .new(|_| DataManager::new(workspace.clone(), shell))
                    .into(),
            };
            let page = cx.new(|cx| SettingsView::new(workspace, about, managers, window, cx));
            self.subscriptions.push(cx.subscribe_in(
                &page,
                window,
                |this, page, event, window, cx| {
                    this.follow_settings(page, *event, window, cx);
                },
            ));
            self.settings = Some(page);
        }
    }

    fn follow_settings(
        &mut self,
        page: &Entity<SettingsView>,
        event: SettingsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SettingsEvent::PickStatusEnd(at) = event;
        let home = page.focus_handle(cx);
        self.pick_time(Waiting::Status, at, home, window, cx);
    }

    pub(super) fn end_status_at(&self, until: Moment, cx: &mut Context<Self>) {
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.set_span(Span::Until(until), cx));
        }
    }

    pub(super) fn follow_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = Preferences::get(cx).locale;
        if locale != self.locale {
            self.locale = locale;
            self.refresh_text(window, cx);
        }
        // What counts as waiting is a preference too.
        self.name_window(window, cx);
        cx.notify();
    }

    pub(super) fn refresh_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_chats(window, cx);
        self.refresh_manage(window, cx);
        if let Some(page) = &self.task_page {
            page.update(cx, |page, cx| page.refresh_text(window, cx));
        }
        if let Some(Panel::Thread(thread)) = &self.panel {
            thread.update(cx, |thread, cx| thread.refresh_text(window, cx));
        }
        if let Some(Panel::Task(panel)) = &self.panel {
            panel.update(cx, |panel, cx| panel.refresh_text(window, cx));
        }
        if let Some(Panel::Approval(panel)) = &self.panel {
            panel.update(cx, |panel, cx| panel.refresh_text(window, cx));
        }
        for panel in self.unsent_reasons.values() {
            panel.update(cx, |panel, cx| panel.refresh_text(window, cx));
        }
        for thread in &self.unsent_replies {
            thread.update(cx, |thread, cx| thread.refresh_text(window, cx));
        }
        for panel in self.unsent.values() {
            panel.update(cx, |panel, cx| panel.refresh_text(window, cx));
        }
        for tasks in self.tasks.values() {
            tasks.update(cx, |tasks, cx| tasks.refresh_text(window, cx));
        }
        self.pages.refresh_text(window, cx);
        if let Some(threads) = &self.threads {
            threads.update(cx, |threads, cx| threads.refresh_text(window, cx));
        }
        if let Some(search) = &self.search {
            search.update(cx, |search, cx| search.refresh_text(window, cx));
        }
        if let Some(channels) = &self.channels {
            channels.update(cx, |channels, cx| channels.refresh_text(window, cx));
        }
    }
}
