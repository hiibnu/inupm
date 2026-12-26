use gpui_kit::{
    AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::TaskSlip;
use inupm_domain::{
    Capability, Contact, ConversationId, Member, MemberId, Presence, Status, Workspace,
};
use inupm_office::OfficeView;
use inupm_settings::Section;
use inupm_ui::{
    PersonToken, PresenceDot, TokenSize, TypeScale, availability_label, moment_label, text,
    until_label, zone_label,
};

use crate::{Shell, conversation_panel, meetings, pins, shell::DetailsAction};

pub fn render(
    id: MemberId,
    workspace: &Entity<Workspace>,
    (office, here): (Option<&Entity<OfficeView>>, Option<ConversationId>),
    shell: &WeakEntity<Shell>,
    scroll: &ScrollHandle,
    cx: &App,
) -> AnyElement {
    let data = workspace.read(cx);
    let Some(member) = data.member(id) else {
        return div().into_any_element();
    };
    let muted = cx.theme().muted_foreground;
    // The chat on screen has a composer already.
    let is_beside = here.is_some_and(|here| data.direct_with(id) == Some(here));
    let knows_contact = data.offers(Capability::Contact);
    let can_message = data.offers(Capability::DirectMessages) || data.direct_with(id).is_some();
    let message = id != data.me() && !is_beside && can_message;
    let message = message.then(|| message_button(id, shell));
    // From here others can be brought along.
    let can_add = is_beside && id != data.me() && data.offers(Capability::DirectMessages);
    let add_people = here.filter(|_| can_add).map(|chat| {
        conversation_panel::action(
            "add-people",
            "channel.add_people",
            AppIcon::UserRoundPlus,
            (chat, DetailsAction::AddPeople),
            shell,
            cx,
        )
    });
    let can_call = id != data.me() && data.offers(Capability::Calls);
    let call = can_call.then(|| call_button(id, shell, cx));
    // Whoever is offline is not on the floor either.
    let is_there = data
        .presence_of(id)
        .is_some_and(|it| it != Presence::Offline)
        && id != data.me()
        && data.offers(Capability::Office);
    let encounter = is_there.then(|| encounter(id, office, shell, cx));
    let pins = here
        .filter(|_| is_beside)
        .and_then(|here| pins::render(here, workspace, shell, cx));
    let chat = here.filter(|_| is_beside && id != data.me());
    let chat = chat.and_then(|here| data.conversation(here));
    let meetings = chat.and_then(|chat| meetings::ahead(chat, data, shell, cx));
    let hearing = chat.map(|chat| conversation_panel::hearing_row(chat, data, shell, cx));

    div()
        .id("person-panel")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(
            v_flex()
                .px_6()
                .pb_6()
                .gap_6()
                .child(
                    v_flex()
                        .items_center()
                        .gap_4()
                        .child(PersonToken::new(member).size(TokenSize::Hero))
                        .child(
                            v_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .type_title()
                                        .text_center()
                                        .child(SharedString::from(&member.name)),
                                )
                                .when(!member.role.is_empty(), |names| {
                                    names.child(
                                        div()
                                            .type_message()
                                            .text_color(muted)
                                            .child(SharedString::from(&member.role)),
                                    )
                                }),
                        )
                        .children(presence_line(member, data, cx))
                        .children(data.status(id).map(|status| status_line(status, data, cx)))
                        .children(message)
                        .children((id == data.me()).then(|| edit_button(shell, cx)))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .justify_center()
                                .gap_2()
                                .children(call)
                                .children(add_people)
                                .children(encounter),
                        ),
                )
                .children(knows_contact.then(|| contact(member, data, cx)))
                .children(hearing)
                .children(meetings)
                .children(pins)
                .child(their_tasks(id, data, shell, cx)),
        )
        .into_any_element()
}

/// Whether someone is there, if anybody knows.
fn presence_line(member: &Member, data: &Workspace, cx: &App) -> Option<impl IntoElement + use<>> {
    let dot = PresenceDot::of(member, data).filter(|_| data.offers(Capability::Presence))?;
    Some(
        h_flex()
            .px_3()
            .py_1p5()
            .gap_2()
            .rounded_full()
            .bg(cx.theme().muted)
            .type_meta()
            .child(dot)
            .child(availability_label(member, data)),
    )
}

fn their_tasks(
    id: MemberId,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let tasks = slips(id, data, shell);
    let none = tasks.is_empty().then(|| {
        div()
            .p_4()
            .rounded(rems(1.))
            .bg(cx.theme().muted)
            .type_row()
            .text_color(cx.theme().muted_foreground)
            .child(text("person.no_tasks"))
    });
    v_flex()
        .gap_3()
        .child(
            div()
                .type_row()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text("person.tasks")),
        )
        .children(tasks)
        .children(none)
}

fn message_button(member: MemberId, shell: &WeakEntity<Shell>) -> Button {
    let shell = shell.clone();
    Button::new("send-message")
        .primary()
        .large()
        .icon(AppIcon::MessageCircle)
        .label(text("person.send_message"))
        .on_click(move |_, window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.write_to(member, window, cx);
            });
        })
}

fn call_button(member: MemberId, shell: &WeakEntity<Shell>, cx: &App) -> Button {
    let shell = shell.clone();
    Button::new("call-person")
        .outline()
        .border_color(cx.theme().border)
        .icon(AppIcon::Phone)
        .label(text("person.call"))
        .on_click(move |_, window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.call_person(member, window, cx);
            });
        })
}

fn status_line(status: &Status, data: &Workspace, cx: &App) -> impl IntoElement + use<> {
    let until = status.until.map(|until| until_label(until, data.now()));
    v_flex()
        .items_center()
        .text_center()
        .child(div().type_message().child(SharedString::from(&status.text)))
        .children(until.map(|until| {
            div()
                .type_meta()
                .tabular()
                .text_color(cx.theme().muted_foreground)
                .child(until)
        }))
}

fn edit_button(shell: &WeakEntity<Shell>, cx: &App) -> Button {
    let shell = shell.clone();
    Button::new("edit-profile")
        .outline()
        .border_color(cx.theme().border)
        .label(text("settings.edit_profile"))
        .on_click(move |_, window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.open_settings(Some(Section::Profile), window, cx);
            });
        })
}

/// How to reach someone outside this application, and what time it is there.
fn contact(member: &Member, data: &Workspace, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let Contact {
        team,
        phone,
        email,
        zone,
    } = &member.contact;
    let local = moment_label(zone.local(data.now()));
    let local = format!("{local} {}", zone_label(*zone));
    let rows = [
        (AppIcon::UsersRound, "settings.team", team.to_string()),
        (AppIcon::Phone, "settings.phone", phone.to_string()),
        (AppIcon::Mail, "settings.email", email.to_string()),
        (AppIcon::Clock, "person.local_time", local),
    ];
    let rows = rows
        .into_iter()
        .filter(|row| !row.2.is_empty())
        .map(|(icon, name, value)| {
            h_flex()
                .id(name)
                .test_support()
                .aria_label(format!("{}: {value}", text(name)))
                .gap_3()
                .child(Icon::new(icon).small().text_color(theme.muted_foreground))
                .child(div().flex_1().min_w_0().type_row().tabular().child(value))
        });
    v_flex()
        .gap_3()
        .p_4()
        .rounded(rems(1.))
        .bg(theme.muted)
        .children(rows)
}

/// What people can do in the office. A wave needs both to be there.
fn encounter(
    id: MemberId,
    office: Option<&Entity<OfficeView>>,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let border = cx.theme().border;
    let (wave, visit) = (office.cloned(), shell.clone());
    h_flex()
        .gap_2()
        .children(wave.map(|wave| {
            Button::new("wave-at-person")
                .outline()
                .border_color(border)
                .icon(AppIcon::Hand)
                .label(text("office.wave"))
                .on_click(move |_, window, cx| {
                    wave.update(cx, |office, cx| office.wave_at(id, window, cx));
                })
        }))
        .child(
            Button::new("visit-person")
                .outline()
                .border_color(border)
                .icon(AppIcon::Footprints)
                .label(text("office.visit"))
                .on_click(move |_, window, cx| {
                    // An error means the window closed.
                    _ = visit.update(cx, |shell, cx| shell.visit_person(id, window, cx));
                }),
        )
}

/// The tasks someone works on, each a way to its details.
fn slips(id: MemberId, data: &Workspace, shell: &WeakEntity<Shell>) -> Vec<TaskSlip> {
    data.tasks()
        .filter(|task| task.is_worked_on_by(id) && data.is_project_open(task.project))
        .map(|task| {
            let shell = shell.clone();
            // Someone else's face says that this person only helps.
            let owner = data.member(task.owner).filter(|owner| owner.id != id);
            TaskSlip::new(task, owner, data).on_open(move |task, window, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.open_task(task, true, window, cx);
                });
            })
        })
        .collect()
}
