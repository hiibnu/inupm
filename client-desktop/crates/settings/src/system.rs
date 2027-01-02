use gpui_kit::{
    App, Entity, IntoElement, ParentElement, Styled, Window,
    component::{ActiveTheme, WindowExt, button::Button, h_flex, switch::Switch, v_flex},
};
use inupm_domain::{Connection, Workspace};
use inupm_ui::{COMMAND_KEY, Preferences, notice, text, text_with};

use crate::{
    About, Managers,
    controls::{block, choices, note, option, row, rows, segments},
};

/// Identifies the notification about restored defaults.
pub(crate) struct Restored;

pub fn render(
    about: &About,
    managers: &Managers,
    workspace: &Entity<Workspace>,
    cx: &App,
) -> impl IntoElement + use<> {
    let preferences = Preferences::get(cx);
    let label = |name: &str| text(&format!("settings.{name}"));
    let hint = |name: &str| Some(text(&format!("settings.{name}_hint")));
    let enter_hint = text_with("settings.enter_sends_hint", "cmd", COMMAND_KEY);
    let enter = Switch::new("enter-sends")
        .checked(preferences.enter_sends)
        .accessibility_label(label("enter_sends"))
        .on_change(|is_on, _, cx| {
            Preferences::change(cx, |preferences| preferences.enter_sends = *is_on);
        });
    let general = rows(
        [
            row(
                label("language"),
                None,
                choices(
                    preferences.locale,
                    |preferences| &mut preferences.locale,
                    cx,
                ),
                cx,
            ),
            row(
                label("clock"),
                None,
                choices(preferences.clock, |preferences| &mut preferences.clock, cx),
                cx,
            ),
            row(
                label("start"),
                hint("start"),
                choices(preferences.start, |preferences| &mut preferences.start, cx),
                cx,
            ),
            row(label("enter_sends"), Some(enter_hint), enter, cx),
            row(
                label("motion"),
                hint("motion"),
                choices(
                    preferences.motion,
                    |preferences| &mut preferences.motion,
                    cx,
                ),
                cx,
            ),
            row(
                label("answers"),
                hint("answers"),
                choices(
                    preferences.answers,
                    |preferences| &mut preferences.answers,
                    cx,
                ),
                cx,
            ),
        ],
        cx,
    );
    let is_default = *preferences == Preferences::default();
    let restore = Button::new("restore-defaults")
        .outline()
        .label(label("restore"))
        .on_click(|_, window, cx| restore(window, cx));
    v_flex()
        .gap_10()
        .child(general)
        .children(managers.startup.clone())
        .children((!is_default).then(|| {
            block("settings.defaults", Some("settings.defaults_hint"), cx)
                .child(h_flex().child(restore))
        }))
        .child(managers.data.clone())
        .children((!workspace.read(cx).is_on_server()).then(|| {
            block("settings.connection", Some("settings.connection_hint"), cx)
                .child(h_flex().child(connection(workspace, cx)))
        }))
        .child(
            block("settings.about", None, cx)
                .child(note(
                    text_with("settings.version", "version", &about.version),
                    cx,
                ))
                .children(managers.updates.clone()),
        )
}

/// A stand-in for the network, where there is no server.
fn connection(workspace: &Entity<Workspace>, cx: &App) -> impl IntoElement + use<> {
    let current = workspace.read(cx).connection();
    let options = Connection::ALL.map(|choice| {
        let (id, label) = match choice {
            Connection::Online => ("connection-online", "settings.connection_online"),
            Connection::Offline => ("connection-offline", "settings.connection_offline"),
            // Nobody chooses the last one.
            Connection::Failing | Connection::Ended => {
                ("connection-failing", "settings.connection_failing")
            }
        };
        let (label, is_chosen) = (text(label), choice == current);
        let workspace = workspace.clone();
        let option = option(id, label.clone(), is_chosen, move |_, _, cx| {
            workspace.update(cx, |workspace, cx| {
                if workspace.set_connection(choice) {
                    cx.notify();
                }
            });
        });
        (option, label, is_chosen)
    });
    segments("connection", text("settings.connection"), options, cx)
}

fn restore(window: &mut Window, cx: &mut App) {
    let before = Preferences::get(cx).clone();
    Preferences::change(cx, |preferences| *preferences = Preferences::default());
    let undo = notice(|| text("settings.restored"))
        .id::<Restored>()
        .action(move |_, _, cx| {
            let before = before.clone();
            Button::new("undo-restore")
                .outline()
                .border_color(cx.theme().border)
                .label(text("task.undo"))
                .on_click(cx.listener(move |note, _, window, cx| {
                    let before = before.clone();
                    Preferences::change(cx, |preferences| *preferences = before);
                    note.dismiss(window, cx);
                }))
        })
        .autohide(true);
    window.push_notification(undo, cx);
}
