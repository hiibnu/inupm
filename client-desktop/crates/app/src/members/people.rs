//! The rows of people, with their role and what can be done about them.

use gpui_kit::{
    AnyElement, App, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Access, Member, MemberId, Query, StaffChange, Workspace};
use inupm_ui::{
    PersonToken, Reach, TypeScale, choose, notice, person_link, show_person, text, text_with,
    text_with_all, undo_button,
};

use super::{access_label, page::MembersView, quota::open_quota};
use crate::shell::Warning;

/// Identifies the notification about a change of someone.
struct StaffChanged;

fn fits(member: &Member, query: &Query) -> bool {
    let (contact, access) = (&member.contact, access_label(member.access));
    let texts: [&str; 5] = [
        &member.name,
        &member.role,
        &contact.email,
        &contact.team,
        &access,
    ];
    query.is_empty() || texts.iter().any(|text| query.score(text).is_some())
}

impl MembersView {
    /// Everyone on the page who fits, those who left last.
    pub fn found(&self, cx: &App) -> (Vec<MemberId>, Vec<MemberId>) {
        let query = Query::new(&self.field.read(cx).value());
        let data = self.workspace.read(cx);
        let ids = |people: &[Member]| {
            let people = people.iter().filter(|member| fits(member, &query));
            people.map(|member| member.id).collect()
        };
        (ids(data.members()), ids(data.former_members()))
    }

    pub(super) fn everyone(&self, cx: &App) -> impl Iterator<Item = u64> + use<> {
        let (active, former) = self.found(cx);
        active.into_iter().chain(former).map(|id| id.0)
    }

    pub(super) fn render_people(&self, cx: &mut Context<Self>) -> AnyElement {
        let (active, former) = self.found(cx);
        let muted = cx.theme().muted_foreground;
        let is_empty = active.is_empty() && former.is_empty();
        let rows: Vec<_> = active
            .into_iter()
            .filter_map(|id| self.render_person(id, cx))
            .collect();
        let former: Vec<_> = former
            .into_iter()
            .filter_map(|id| self.render_former(id, cx))
            .collect();
        v_flex()
            .children(rows)
            .when(!former.is_empty(), |list| {
                list.child(
                    div()
                        .px_3()
                        .pt_6()
                        .pb_1()
                        .type_row()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text("member.former")),
                )
                .children(former)
            })
            .when(is_empty, |list| {
                list.child(
                    div()
                        .px_3()
                        .type_row()
                        .text_color(muted)
                        .child(text("channel.nobody_found")),
                )
            })
            .into_any_element()
    }

    fn render_person(&self, id: MemberId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let member = data.member(id)?;
        let name = SharedString::from(&member.name);
        let is_me = id == data.me();
        let below = [&member.role, &member.contact.team, &member.contact.email];
        let below: Vec<_> = below
            .into_iter()
            .map(|it| &**it)
            .filter(|it| !it.is_empty())
            .collect();
        let mut below = below.join(" · ");
        if data.waits_for(id) {
            if !below.is_empty() {
                below.push_str(" · ");
            }
            below.push_str(&text("member.waits"));
        }
        let below = SharedString::from(below);
        let role = access_label(member.access);
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let face = person_link(
            ("member-face", id.0),
            member,
            Reach::Keyboard,
            PersonToken::new(member),
            cx,
        );
        Some(
            h_flex()
                .id(("member", id.0))
                .test_support()
                .role(Role::Group)
                .aria_label(format!("{name}, {role}, {below}"))
                .relative()
                .child(self.marks.note(id.0, &self.scroll))
                .min_h(rems(4.))
                .px_3()
                .gap_3()
                .rounded(rems(0.75))
                .hover(|style| style.bg(hover))
                .child(face)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .gap_2()
                                .type_row()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(name),
                                )
                                .when(is_me, |line| {
                                    line.child(
                                        div()
                                            .flex_none()
                                            .text_color(muted)
                                            .child(text("member.you")),
                                    )
                                }),
                        )
                        .when(!below.is_empty(), |words| {
                            words.child(div().type_meta().truncate().text_color(muted).child(below))
                        }),
                )
                .child(self.render_role(id, member.access, cx))
                .child(self.render_menu(id, cx))
                .into_any_element(),
        )
    }

    /// The role as a menu, or as a word where nothing can be chosen.
    fn render_role(&self, id: MemberId, current: Access, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let choices = Access::ALL.into_iter();
        let choices: Vec<_> = choices
            .filter(|to| *to == current || data.can_set_access(id, *to))
            .map(|to| (to, access_label(to)))
            .collect();
        let muted = cx.theme().muted_foreground;
        let label = access_label(current);
        if choices.len() < 2 {
            return div()
                .flex_none()
                .px_3()
                .type_row()
                .text_color(muted)
                .child(label)
                .into_any_element();
        }
        let name = data.member(id).map_or_default(|it| it.name.to_string());
        let spoken = text_with_all("member.role_of", &[("name", &name), ("role", &label)]);
        let view = cx.weak_entity();
        Button::new(("member-role", id.0))
            .ghost()
            .accessibility_label(spoken)
            .child(
                h_flex()
                    .gap_2()
                    .type_row()
                    .child(label)
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .dropdown_menu(move |menu, _, _| {
                let view = view.clone();
                choose(menu, &choices, current, move |to, window, cx| {
                    // An error means the window closed.
                    _ = view.update(cx, |view, cx| view.set_access(id, to, window, cx));
                })
            })
            .into_any_element()
    }

    fn render_menu(&self, id: MemberId, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let can_end = data.can_deactivate(id);
        let can_set_quota = data.can_set_leave_rules();
        let name = data.member(id).map_or_default(|it| it.name.to_string());
        let label = text_with("channel.menu_of", "name", &name);
        let view = cx.weak_entity();
        Button::new(("member-menu", id.0))
            .ghost()
            .size(rems(2.))
            .icon(IconName::Ellipsis)
            .accessibility_label(label.clone())
            .tooltip(label)
            .dropdown_menu(move |menu, _, _| {
                let view = view.clone();
                let profile = PopupMenuItem::new(text("channel.view_profile"))
                    .on_click(move |_, window, cx| show_person(id, window, cx));
                let quota = view.clone();
                let menu = menu.item(profile).when(can_set_quota, |menu| {
                    let item = PopupMenuItem::new(text("member.quota"));
                    menu.item(item.on_click(move |_, window, cx| {
                        // An error means the window closed.
                        _ = quota.update(cx, |view, cx| {
                            open_quota(&view.workspace, id, window, cx);
                        });
                    }))
                });
                menu.when(can_end, |menu| {
                    let end = PopupMenuItem::new(text("member.deactivate"));
                    menu.separator().item(end.on_click(move |_, window, cx| {
                        // An error means the window closed.
                        _ = view.update(cx, |view, cx| view.ask_deactivate(id, window, cx));
                    }))
                })
            })
    }

    fn render_former(&self, id: MemberId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let member = data.member(id)?;
        let name = SharedString::from(&member.name);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let can_restore = data.can_restore(id);
        let below = [&member.role, &member.contact.email];
        let mut below: Vec<_> = below.into_iter().map(ToString::to_string).collect();
        below.retain(|it| !it.is_empty());
        if data.waits_for(id) {
            below.push(text("member.waits").to_string());
        }
        let below = below.join(" · ");
        Some(
            h_flex()
                .id(("former", id.0))
                .test_support()
                .role(Role::Group)
                .aria_label(format!("{name}, {}", text("member.former")))
                .relative()
                .child(self.marks.note(id.0, &self.scroll))
                .min_h(rems(4.))
                .px_3()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .opacity(0.55)
                        .child(PersonToken::new(member)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .text_color(muted)
                        .child(div().type_row().truncate().child(name))
                        .when(!below.is_empty(), |words| {
                            words.child(div().type_meta().truncate().child(below))
                        }),
                )
                .when(can_restore, |row| {
                    row.child(
                        Button::new(("restore-member", id.0))
                            .outline()
                            .border_color(border)
                            .label(text("member.restore"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.restore(id, window, cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    // Changes

    fn set_access(
        &mut self,
        id: MemberId,
        to: Access,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let role = access_label(to);
        self.change(
            id,
            window,
            cx,
            |data| data.set_access(id, to),
            move |name| text_with_all("member.now", &[("name", name), ("role", &role)]),
        );
    }

    /// A server does not bring the channels of someone back, so there it asks
    /// first instead of offering to undo it.
    fn ask_deactivate(&mut self, id: MemberId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if !data.is_on_server() {
            self.deactivate(id, window, cx);
            return;
        }
        let name = data.member(id).map_or_default(|it| it.name.to_string());
        let view = cx.weak_entity();
        Warning {
            title: text_with("member.end_title", "name", &name),
            words: text("member.end_words"),
            stay: text("welcome.cancel"),
            go_on: text("member.deactivate"),
        }
        .open(
            move |window, cx| {
                // An error means the window closed.
                _ = view.update(cx, |view, cx| view.deactivate(id, window, cx));
            },
            window,
            cx,
        );
    }

    fn deactivate(&mut self, id: MemberId, window: &mut Window, cx: &mut Context<Self>) {
        let change = |data: &mut Workspace| data.deactivate(id);
        self.change(id, window, cx, change, |name| {
            text_with("member.deactivated", "name", name)
        });
        // The row that had the keyboard is gone.
        self.focus(window, cx);
    }

    fn restore(&mut self, id: MemberId, window: &mut Window, cx: &mut Context<Self>) {
        let change = |data: &mut Workspace| data.restore_member(id);
        self.change(id, window, cx, change, |name| {
            text_with("member.restored", "name", name)
        });
        self.focus(window, cx);
    }

    /// Changes something about a person and offers to undo it.
    fn change(
        &self,
        id: MemberId,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace) -> Option<StaffChange>,
        words: impl Fn(&str) -> SharedString,
    ) {
        let member = self.workspace.read(cx).member(id);
        let name = member.map_or_default(|member| member.name.to_string());
        let change = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            change(workspace)
        });
        let Some(change) = change else {
            return;
        };
        if change.is_asked() && !change.can_undo() {
            // The row says that it waits.
            return;
        }
        let (workspace, words) = (self.workspace.clone(), words(&name));
        let undo = notice(move || words.clone())
            .id1::<StaffChanged>(("staff", id.0))
            .action(undo_button("undo-staff", move |window, cx| {
                let is_back = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    workspace.undo_staff_change(&change)
                });
                if !is_back {
                    let sorry = notice(|| text("name.not_back")).autohide(true);
                    window.push_notification(sorry, cx);
                }
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}
