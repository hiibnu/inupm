use gpui_kit::{
    App, IntoElement, Keystroke, ParentElement, Styled,
    component::{h_flex, kbd::Kbd, v_flex},
};
use inupm_domain::{Capability, Workspace};
use inupm_ui::text;

use crate::controls::{block, row, rows};

/// Shortcuts that work in one part of the application.
pub struct ShortcutGroup {
    /// Locale key.
    pub title: &'static str,
    /// Locale key of what happens, and every keystroke that does it.
    pub items: &'static [(&'static str, &'static [&'static str])],
}

/// What a group or a shortcut is about, by its locale key, where a server may
/// lack it.
fn needed(key: &str) -> Option<Capability> {
    Some(match key {
        "shortcuts.toggle_office" | "shortcuts.office" => Capability::Office,
        "shortcuts.latest_news" | "shortcuts.inbox" => Capability::Inbox,
        "shortcuts.ask_approval" | "shortcuts.approvals" => Capability::Approvals,
        "shortcuts.send_now" | "shortcuts.move_waiting" => Capability::ScheduledMessages,
        "shortcuts.call" => Capability::Calls,
        "tabs.docs" => Capability::Documents,
        "rule.page" => Capability::Automation,
        _ => return None,
    })
}

pub fn render(
    groups: &'static [ShortcutGroup],
    data: &Workspace,
    cx: &App,
) -> impl IntoElement + use<> {
    let is_there = |key: &str| match key {
        // A server has them, and guests see none.
        "shortcuts.goals" => data.can_set_goals(),
        _ => needed(key).is_none_or(|it| data.offers(it)),
    };
    let groups = groups.iter().filter(|group| is_there(group.title));
    v_flex().gap_10().children(groups.map(|group| {
        let items = group.items.iter().filter(|(label, _)| is_there(label));
        block(group.title, None, cx).child(rows(
            items.map(|(label, keys)| {
                let keys = keys
                    .iter()
                    .filter_map(|keys| Keystroke::parse(keys).ok())
                    .map(Kbd::new);
                row(text(label), None, h_flex().gap_2().children(keys), cx)
            }),
            cx,
        ))
    }))
}
