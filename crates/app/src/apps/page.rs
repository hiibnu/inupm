//! The apps that are in a channel, and the services that could be.

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, IconName,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{AppId, Permission, Service, Workspace};
use inupm_ui::{
    IconTile, Marks, Returns, Sight, TypeScale, robot_tint, service_icon, text, text_with,
    text_with_all,
};

use super::words;
use crate::{automation::chat_name, pages};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppsEvent {
    Add(Service),
    Edit(AppId),
    Remove(AppId),
    /// Post a message as the service would.
    Try(AppId),
    CopyAddress(AppId),
}

pub struct AppsView {
    workspace: Entity<Workspace>,
    scroll: ScrollHandle,
    marks: Marks,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<AppsEvent> for AppsView {}

impl Focusable for AppsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Returns for AppsView {
    fn sights(&self, cx: &App) -> Vec<Sight> {
        let apps = self.workspace.read(cx).apps().map(|app| app.id.0);
        self.marks.sight(&self.scroll, apps)
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        let apps = self.workspace.read(cx).apps().map(|app| app.id.0);
        self.marks.return_to(sights, apps);
        cx.notify();
    }
}

impl AppsView {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self {
            workspace,
            scroll: ScrollHandle::new(),
            marks: Marks::default(),
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    fn render_app(&self, id: AppId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let app = data.app(id)?;
        let name = SharedString::from(&app.name);
        let is_webhook = app.service == Service::Webhook;
        let [service, ..] = words(app.service);
        let place = chat_name(app.chat, data);
        let below = [("service", &*service), ("place", &*place)];
        let below = text_with_all("app.posts_in", &below);
        let can_change = data.may(Permission::ConnectApps);
        let can_try = data.can_write(app.chat);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let view = cx.entity();
        let menu = Button::new(("app-menu", id.0))
            .ghost()
            .size(rems(2.))
            .icon(IconName::Ellipsis)
            .accessibility_label(text_with("channel.menu_of", "name", &name))
            .tooltip(text_with("channel.menu_of", "name", &name))
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &str, event: AppsEvent| {
                    let view = view.clone();
                    PopupMenuItem::new(text(label)).on_click(move |_, _, cx| {
                        view.update(cx, |_, cx| cx.emit(event));
                    })
                };
                menu.when(is_webhook, |menu| {
                    menu.item(item("app.copy_address", AppsEvent::CopyAddress(id)))
                })
                .item(item("app.edit", AppsEvent::Edit(id)))
                .separator()
                .item(item("app.remove", AppsEvent::Remove(id)))
            });
        Some(
            h_flex()
                .id(("app", id.0))
                .test_support()
                .role(Role::Group)
                .aria_label(format!("{name}, {below}"))
                .relative()
                .child(self.marks.note(id.0, &self.scroll))
                .w_full()
                .min_h(rems(4.25))
                .px_3()
                .py_2()
                .gap_3()
                .child(IconTile::new(
                    service_icon(app.service),
                    robot_tint(cx),
                    2.5,
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .type_row()
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(name),
                        )
                        .child(div().type_meta().truncate().text_color(muted).child(below)),
                )
                .when(can_change && can_try, |row| {
                    row.child(
                        Button::new(("try-app", id.0))
                            .outline()
                            .border_color(border)
                            .label(text("app.try"))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(AppsEvent::Try(id));
                            })),
                    )
                })
                .when(can_change, |row| row.child(menu))
                .into_any_element(),
        )
    }

    fn render_services(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.workspace.read(cx).may(Permission::ConnectApps) {
            return None;
        }
        let theme = cx.theme();
        let (muted, border, ring, hover) = (
            theme.muted_foreground,
            theme.border,
            theme.ring,
            theme.list_hover,
        );
        let tint = robot_tint(cx);
        let cards = Service::ALL.into_iter().enumerate().map(|(ix, service)| {
            let [name, hint, _] = words(service);
            h_flex()
                .id(("service", ix))
                .test_support()
                .role(Role::Button)
                .aria_label(format!(
                    "{}. {hint}",
                    text_with("app.add_named", "name", &name)
                ))
                .focusable()
                .tab_index(0)
                .flex_1()
                .min_w(relative(0.4))
                .items_start()
                .p_4()
                .gap_3()
                .rounded(rems(1.))
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_color(ring))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(AppsEvent::Add(service))))
                .child(IconTile::new(service_icon(service), tint, 2.5))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(div().type_row().font_weight(FontWeight::MEDIUM).child(name))
                        .child(div().type_meta().text_color(muted).child(hint))
                        .child(
                            div()
                                .type_meta()
                                .text_color(muted)
                                .font_weight(FontWeight::MEDIUM)
                                .child(text("app.not_connected")),
                        ),
                )
        });
        Some(
            v_flex()
                .gap_3()
                .child(heading("app.services"))
                .child(
                    h_flex()
                        .px_3()
                        .items_stretch()
                        .flex_wrap()
                        .gap_3()
                        .children(cards),
                )
                .into_any_element(),
        )
    }
}

fn heading(words: &str) -> impl IntoElement + use<> {
    div()
        .px_3()
        .type_row()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text(words))
}

impl Render for AppsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ids: Vec<_> = self.workspace.read(cx).apps().map(|app| app.id).collect();
        let is_empty = ids.is_empty();
        let apps: Vec<_> = ids
            .into_iter()
            .filter_map(|id| self.render_app(id, cx))
            .collect();
        let services = self.render_services(cx);
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .child(pages::header(
                AppIcon::Blocks,
                robot_tint(cx),
                text("app.page"),
                text("app.page_hint"),
                cx,
            ))
            .child(
                div()
                    .id("apps")
                    .track_focus(&self.focus)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("apps-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(
                                v_flex()
                                    .px_3()
                                    .pt_2()
                                    .pb_8()
                                    .gap_8()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(heading("app.added"))
                                            .children(apps)
                                            .when(is_empty, |list| {
                                                list.child(
                                                    div()
                                                        .px_3()
                                                        .type_row()
                                                        .text_color(muted)
                                                        .child(text("app.none")),
                                                )
                                            }),
                                    )
                                    .children(services),
                            ),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}
