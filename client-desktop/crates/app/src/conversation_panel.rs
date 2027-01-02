//! Who is in a channel or a group, and what can be done with it.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::Button,
        h_flex,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    Capability, Conversation, ConversationId, ConversationKind, MemberId, Permission, Workspace,
};
use inupm_ui::{TypeScale, attention_button, choose, conversation_tile, member_count, text};

use crate::{
    Shell, meetings, nav::RowMenu, person_panel, person_row::member_row, pins, shell::DetailsAction,
};

/// For a direct chat this is the profile of the other person.
pub fn render(
    id: ConversationId,
    workspace: &Entity<Workspace>,
    shell: &WeakEntity<Shell>,
    scroll: &ScrollHandle,
    cx: &App,
) -> AnyElement {
    let data = workspace.read(cx);
    let Some(chat) = data.conversation(id) else {
        return div().into_any_element();
    };
    if let ConversationKind::Direct(member) = chat.kind {
        return person_panel::render(member, workspace, (None, Some(id)), shell, scroll, cx);
    }
    let people = chat.members.iter().filter_map(|id| data.member(*id));
    let people = people.map(|member| {
        let role = data.is_manager(chat, member.id);
        let role = role.then(|| text("channel.manager"));
        let menu = member_menu(chat, member.id, data, shell);
        member_row(member, data, role, menu, shell, cx)
    });
    let is_open = data.is_in(chat) && !chat.is_archived;
    let can_change = data.can_manage(chat) && !chat.is_archived;
    let can_change = can_change && data.offers(Capability::Channels);

    div()
        .id("conversation-panel")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(
            v_flex()
                .px_6()
                .pb_6()
                .gap_6()
                .child(summary(chat, cx))
                .children(pins::render(id, workspace, shell, cx))
                .when(chat.is_channel(), |panel| {
                    panel.children(project_row(chat, can_change, data, shell, cx))
                })
                .when(is_open, |panel| {
                    panel.child(hearing_row(chat, data, shell, cx))
                })
                .children(actions(chat, data, shell, cx))
                .children(meetings::ahead(chat, data, shell, cx))
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex()
                                .min_h(rems(2.25))
                                .justify_between()
                                .child(
                                    div()
                                        .type_row()
                                        .tabular()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(member_count(chat)),
                                )
                                .when(data.can_add_people(chat), |heading| {
                                    heading.child(action(
                                        "add-people",
                                        "channel.add_people",
                                        AppIcon::UserRoundPlus,
                                        (id, DetailsAction::AddPeople),
                                        shell,
                                        cx,
                                    ))
                                }),
                        )
                        .children(people),
                ),
        )
        .into_any_element()
}

/// What can be done with the conversation as a whole.
fn actions(
    chat: &Conversation,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let is_manager = data.can_manage(chat) && data.offers(Capability::Channels);
    let button = |id, label, icon, step| action(id, label, icon, (chat.id, step), shell, cx);
    let edit = (is_manager && !chat.is_archived).then(|| {
        button(
            "edit-channel",
            "channel.edit",
            AppIcon::Pencil,
            DetailsAction::Edit,
        )
    });
    let archive = is_manager.then(|| {
        let (id, label, icon) = if chat.is_archived {
            ("restore-channel", "channel.reopen", AppIcon::Undo2)
        } else {
            ("archive-channel", "channel.archive", AppIcon::Archive)
        };
        button(id, label, icon, DetailsAction::Archive(!chat.is_archived))
    });
    let leave = data.can_leave(chat).then(|| {
        button(
            "leave-channel",
            "channel.leave",
            AppIcon::LogOut,
            DetailsAction::Leave,
        )
    });
    let has_rules = data.may(Permission::SeeOpenPlaces) && data.offers(Capability::Automation);
    let has_rules = has_rules && chat.is_channel();
    let rules = has_rules.then(|| {
        button(
            "channel-rules",
            "rule.page",
            AppIcon::Workflow,
            DetailsAction::Rules,
        )
    });
    let buttons = edit.into_iter().chain(rules).chain(archive).chain(leave);
    let buttons: Vec<_> = buttons.collect();
    (!buttons.is_empty()).then(|| h_flex().flex_wrap().gap_2().children(buttons))
}

/// What the current member can do about someone here, if there is anything.
fn member_menu(
    chat: &Conversation,
    member: MemberId,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
) -> Option<RowMenu> {
    let is_manager = data.is_manager(chat, member);
    let can_set = data.can_set_manager(chat, member);
    let can_remove = data.can_remove(chat, member);
    if !can_set && !can_remove {
        return None;
    }
    let (id, shell) = (chat.id, shell.clone());
    Some(Rc::new(move |menu, _, _| {
        let entry = |label, action| {
            let shell = shell.clone();
            PopupMenuItem::new(text(label)).on_click(move |_, window, cx| {
                follow(&shell, id, action, window, cx);
            })
        };
        let role = if is_manager {
            "channel.drop_manager"
        } else {
            "channel.make_manager"
        };
        menu.when(can_set, |menu| {
            menu.item(entry(role, DetailsAction::Manager(member, !is_manager)))
        })
        .when(can_remove, |menu| {
            menu.when(can_set, PopupMenu::separator).item(entry(
                "channel.remove_person",
                DetailsAction::Remove(member),
            ))
        })
    }))
}

fn summary(chat: &Conversation, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let kind = match (chat.is_channel(), chat.is_archived, chat.is_private) {
        (false, ..) => "channel.group",
        (true, true, _) => "channel.archived_one",
        (true, false, true) => "channel.private",
        (true, false, false) => "channel.public",
    };
    v_flex()
        .items_center()
        .gap_4()
        .child(conversation_tile(chat, 5., cx))
        .child(
            v_flex()
                .w_full()
                .items_center()
                .gap_1()
                .text_center()
                .child(
                    div()
                        .max_w_full()
                        .type_title()
                        .child(SharedString::from(&chat.name)),
                )
                .when(!chat.description.is_empty(), |words| {
                    words.child(
                        div()
                            .max_w_full()
                            .type_message()
                            .text_color(theme.muted_foreground)
                            .child(SharedString::from(&chat.description)),
                    )
                }),
        )
        .child(
            div()
                .px_3()
                .py_1p5()
                .rounded_full()
                .bg(theme.muted)
                .type_meta()
                .child(text(kind)),
        )
}

/// The project that a channel works on. Its tasks and files are in reach here.
fn project_row(
    chat: &Conversation,
    can_change: bool,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let current = data.channel_project(chat.id);
    if current.is_none() && !can_change {
        return None;
    }
    let name = current.and_then(|id| data.project(id));
    let name = name.map_or_else(
        || text("channel.no_project"),
        |project| SharedString::from(&project.name),
    );
    let theme = cx.theme();
    let words = div()
        .flex_1()
        .min_w_0()
        .child(div().type_row().child(text("channel.project")))
        .child(
            div()
                .type_meta()
                .text_color(theme.muted_foreground)
                .child(text("channel.project_hint")),
        );
    let shared = data.projects().into_iter();
    let shared = shared.filter(|it| !it.is_private() && data.can_work_in(it.id));
    let mut choices = vec![(None, text("channel.no_project"))];
    choices.extend(shared.map(|it| (Some(it.id), SharedString::from(&it.name))));
    let (id, shell) = (chat.id, shell.clone());
    let end = if can_change {
        let label = format!("{}: {name}", text("channel.project"));
        Button::new("channel-project")
            .outline()
            .border_color(theme.border)
            .accessibility_label(label)
            .child(
                h_flex()
                    .gap_1p5()
                    .child(div().max_w(rems(10.)).truncate().child(name))
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .xsmall()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .dropdown_menu(move |menu, _, _| {
                let shell = shell.clone();
                choose(menu, &choices, current, move |project, window, cx| {
                    let link = DetailsAction::Project(project);
                    follow(&shell, id, link, window, cx);
                })
            })
            .into_any_element()
    } else {
        div().type_row().child(name).into_any_element()
    };
    Some(h_flex().gap_3().child(words).child(end))
}

/// What the conversation may tell the current member about.
pub fn hearing_row(
    chat: &Conversation,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let (id, shell) = (chat.id, shell.clone());
    let pick = move |hearing, window: &mut gpui_kit::Window, cx: &mut App| {
        follow(&shell, id, DetailsAction::Hear(hearing), window, cx);
    };
    h_flex()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .type_row()
                .child(text("notify.title")),
        )
        .child(attention_button(
            "conversation-news",
            chat,
            data.now(),
            pick,
            cx,
        ))
}

pub fn action(
    id: &'static str,
    label: &str,
    icon: AppIcon,
    (chat, action): (ConversationId, DetailsAction),
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Button {
    let shell = shell.clone();
    Button::new(id)
        .outline()
        .border_color(cx.theme().border)
        .icon(icon)
        .label(text(label))
        .on_click(move |_, window, cx| follow(&shell, chat, action, window, cx))
}

pub fn follow(
    shell: &WeakEntity<Shell>,
    chat: ConversationId,
    action: DetailsAction,
    window: &mut gpui_kit::Window,
    cx: &mut App,
) {
    // An error means the window closed.
    _ = shell.update(cx, |shell, cx| {
        shell.follow_details(chat, action, window, cx);
    });
}
