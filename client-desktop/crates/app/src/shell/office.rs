//! The switch between Work and Office.

use gpui_kit::{AppContext, Context, Window};
use inupm_office::{OfficeEvent, OfficeView, World};

use super::{Mode, Shell};
use inupm_domain::Capability;

use crate::panel::Panel;

impl Shell {
    pub fn set_mode(
        &mut self,
        mode: Mode,
        is_animated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The office is in the main window.
        let is_offered = self.workspace.read(cx).offers(Capability::Office);
        if mode == self.mode || self.is_apart() || mode == Mode::Office && !is_offered {
            return;
        }
        let before: Vec<_> = self.on_screen().collect();
        self.is_animated = is_animated;
        self.mode = mode;
        self.turn(&before, cx);
        if matches!(self.panel, Some(Panel::Conversation(_))) {
            self.panel = None;
            self.is_panel_open = false;
        }
        if mode == Mode::Office && self.office.is_none() {
            self.build_office(window, cx);
        }
        self.show_office(window, cx);
        self.show_members(cx);
        self.watch_call(window, cx);
        self.focus_main(window, cx);
        // What was left in the meantime still lies underneath.
        self.forget_unseen(window, cx);
        cx.notify();
    }

    /// Tells the office whether it is on screen, and closes a panel that only
    /// makes sense next to it.
    pub(super) fn show_office(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_shown = self.mode == Mode::Office;
        if !is_shown && matches!(self.panel, Some(Panel::Room(_))) {
            self.panel = None;
            self.is_panel_open = false;
        }
        if let Some(office) = &self.office {
            office.update(cx, |office, cx| office.set_shown(is_shown, window, cx));
        }
    }

    pub(super) fn build_office(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(world) = World::new(
            data.floor().clone(),
            data.members(),
            data.me(),
            &data.seated(),
        ) else {
            return;
        };
        let office = cx.new(|cx| OfficeView::new(self.workspace.clone(), world, window, cx));
        self.subscriptions.push(
            cx.subscribe_in(&office, window, |this, _, event, window, cx| match *event {
                OfficeEvent::OpenPerson { member, focus } => {
                    this.open_beside_office(Panel::Person(member), focus, window, cx);
                }
                OfficeEvent::OpenRoom { room, focus } => {
                    this.open_beside_office(Panel::Room(room), focus, window, cx);
                }
                OfficeEvent::OpenChannel(channel) => this.open_conversation(channel, window, cx),
                OfficeEvent::Changed => cx.notify(),
            }),
        );
        self.office = Some(office);
    }

    pub(super) fn open_beside_office(
        &mut self,
        panel: Panel,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_panel(panel, window, cx);
        if focus {
            self.panel_focus.focus(window, cx);
            // Only the keyboard asks for focus, and it never waits.
            self.is_animated = false;
        }
    }
}
