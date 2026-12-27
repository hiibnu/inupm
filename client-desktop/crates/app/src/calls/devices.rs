//! The menu for the microphone, the speaker, and the camera of a call.

use std::sync::Arc;

use gpui_kit::{
    Anchor, App, Entity, IntoElement, SharedString,
    component::{
        button::Button,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
};
use inupm_media::Device;
use inupm_ui::{Preferences, text, text_with};

use crate::remote::{Remote, Stay};

type Chosen = fn(&mut Preferences) -> &mut Option<Arc<str>>;

pub fn device_menu(button: Button, remote: &Entity<Remote>) -> impl IntoElement + use<> {
    let remote = remote.clone();
    button
        .tooltip(text("call.devices"))
        .dropdown_menu_with_anchor(Anchor::BottomCenter, move |menu, _, cx| {
            let Some(devices) = remote.read(cx).stay().map(Stay::devices).cloned() else {
                return menu;
            };
            let kinds: [(_, _, Chosen); 3] = [
                ("call.microphone", devices.microphones, |it| {
                    &mut it.microphone
                }),
                ("call.speaker", devices.speakers, |it| &mut it.speaker),
                ("call.camera", devices.cameras, |it| &mut it.camera),
            ];
            let menu = menu.scrollable(true).max_w(gpui_kit::px(340.));
            kinds.into_iter().fold(menu, |menu, (label, all, chosen)| {
                let menu = menu.separator().label(text(label));
                section(menu, &all, chosen, &remote, cx)
            })
        })
}

fn section(
    menu: PopupMenu,
    all: &[Device],
    chosen: Chosen,
    remote: &Entity<Remote>,
    cx: &App,
) -> PopupMenu {
    let Some(usual) = all.first() else {
        return menu.item(PopupMenuItem::new(text("call.no_device")).disabled(true));
    };
    let current = chosen(&mut Preferences::get(cx).clone()).clone();
    // One that is not plugged in is replaced by the usual one.
    let current = current.filter(|id| all.iter().any(|it| it.id == *id));
    let entry = |label: SharedString, id: Option<Arc<str>>| {
        let remote = remote.clone();
        PopupMenuItem::new(label)
            .checked(current == id)
            .on_click(move |_, _, cx| {
                Preferences::change(cx, |all| chosen(all).clone_from(&id));
                remote.update(cx, |remote, cx| remote.choose_devices(cx));
            })
    };
    let usual = text_with("call.usual_device", "name", &usual.name);
    let menu = menu.item(entry(usual, None));
    all.iter().fold(menu, |menu, device| {
        let name = SharedString::from(&*device.name);
        menu.item(entry(name, Some(device.id.clone())))
    })
}
