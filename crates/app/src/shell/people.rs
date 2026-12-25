//! Profiles, and the times when the current member wants to be left alone.

use gpui_kit::{
    App, Context, Entity, SharedString, Window,
    component::menu::{PopupMenu, PopupMenuItem},
};
use inupm_domain::{MemberId, Moment, Robot};
use inupm_settings::Section;
use inupm_ui::{end_label, text, text_with};

use super::{Mode, Shell, windows::in_main};
use crate::panel::Panel;

/// How long nobody should disturb someone who asks for an hour.
const HOUR: u32 = 60;

impl Shell {
    /// Shows who someone is, next to whatever is on screen.
    pub(super) fn show_person(
        &mut self,
        member: MemberId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match member.robot() {
            Some(Robot::Rule(id)) => return self.visit_rule(id, window, cx),
            Some(Robot::App(_)) => return self.open_apps(window, cx),
            None => {}
        }
        let is_keyboard = window.last_input_was_keyboard();
        self.open_panel(Panel::Person(member), window, cx);
        if is_keyboard {
            self.panel_focus.focus(window, cx);
            self.is_animated = false;
        }
    }

    /// The person in the open right panel.
    pub fn shown_person(&self) -> Option<MemberId> {
        match self.panel {
            Some(Panel::Person(id)) if self.is_panel_open => Some(id),
            _ => None,
        }
    }

    /// Goes to the office, which is in the main window, and walks over to
    /// someone.
    pub(crate) fn visit_person(
        &mut self,
        member: MemberId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_apart() {
            // This window is busy until the update ends.
            cx.defer(move |cx| {
                in_main(cx, |shell, window, cx| {
                    shell.visit_person(member, window, cx);
                });
            });
            return;
        }
        self.set_mode(Mode::Office, false, window, cx);
        if let Some(office) = &self.office {
            office.update(cx, |office, cx| office.visit(member, window, cx));
        }
    }

    pub(super) fn be_quiet(&self, until: Moment, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| {
            workspace.set_quiet(until);
            cx.notify();
        });
    }

    /// Ends it, or asks to be left alone for an hour.
    pub(super) fn toggle_quiet(&self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if data.quiet_until(data.me()).is_some() {
            self.mark(cx, inupm_domain::Workspace::end_quiet);
        } else {
            self.be_quiet(data.now().plus_minutes(HOUR), cx);
        }
    }
}

/// Offers to be left alone for a while, or to end that.
pub(super) fn quiet_menu(
    menu: PopupMenu,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let data = shell.read(cx).workspace.read(cx);
    let now = data.now();
    if let Some(until) = data.quiet_until(data.me()) {
        let shell = shell.clone();
        let label = text_with("quiet.until", "at", &end_label(until, now));
        let end = PopupMenuItem::new(text("quiet.end")).on_click(move |_, _, cx| {
            shell.update(cx, |shell, cx| shell.toggle_quiet(cx));
        });
        return menu.label(label).item(end);
    }
    let shell = shell.clone();
    menu.submenu(text("quiet.title"), window, cx, move |menu, _, _| {
        let rest = |label: SharedString, until: Moment| {
            let shell = shell.clone();
            PopupMenuItem::new(label).on_click(move |_, _: &mut Window, cx: &mut App| {
                shell.update(cx, |shell, cx| shell.be_quiet(until, cx));
            })
        };
        let schedule = shell.clone();
        menu.item(rest(text("quiet.half_hour"), now.plus_minutes(30)))
            .item(rest(text("quiet.hour"), now.plus_minutes(HOUR)))
            .item(rest(text("quiet.tomorrow"), now.next_mornings().0))
            .separator()
            .item(
                PopupMenuItem::new(text("quiet.schedule")).on_click(move |_, window, cx| {
                    schedule.update(cx, |shell, cx| {
                        shell.open_settings(Some(Section::Notifications), window, cx);
                    });
                }),
            )
    })
}
