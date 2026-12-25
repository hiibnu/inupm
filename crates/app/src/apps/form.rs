//! The forms of an app: where it posts, and a message to try it with.

use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::Button,
        h_flex,
        input::{Input, InputState, Textarea, TextareaState},
        menu::DropdownMenu,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{App, AppDraft, AppProblem, ConversationId, Service, Workspace};
use inupm_ui::{IconTile, TypeScale, choose, robot_tint, service_icon, text};

use super::words;
use crate::automation::channels;

pub struct AppForm {
    workspace: Entity<Workspace>,
    service: Service,
    name: Entity<InputState>,
    chat: Option<ConversationId>,
    problem: Option<AppProblem>,
}

impl AppForm {
    /// `app` is one that exists already.
    pub fn new(
        workspace: Entity<Workspace>,
        service: Service,
        app: Option<&App>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let [name, ..] = words(service);
        let name = app.map_or(name, |app| (&app.name).into());
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("app.name"))
                .default_value(name)
        });
        let first = || channels(workspace.read(cx)).first().map(|it| it.0);
        let chat = app.map(|app| app.chat).or_else(first);
        Self {
            workspace,
            service,
            name,
            chat,
            problem: None,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    pub fn draft(&self, cx: &gpui_kit::App) -> AppDraft {
        AppDraft {
            service: self.service,
            name: self.name.read(cx).value().into(),
            chat: self.chat,
        }
    }

    pub fn refuse(&mut self, problem: AppProblem, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        if matches!(problem, AppProblem::NoName | AppProblem::LongName) {
            self.focus(window, cx);
        }
        cx.notify();
    }
}

impl Render for AppForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let choices = channels(self.workspace.read(cx));
        let current = self.chat;
        let known = choices.iter().find(|it| Some(it.0) == current);
        let value = known.map_or_else(|| text("rule.choose"), |it| it.1.clone());
        let theme = cx.theme();
        let (muted, border, danger) = (theme.muted_foreground, theme.border, theme.danger);
        let form = cx.weak_entity();
        let chat = Button::new("app-channel")
            .outline()
            .border_color(border)
            .accessibility_label(format!("{}: {value}", text("app.channel")))
            .child(
                h_flex()
                    .gap_2()
                    .type_row()
                    .child(value)
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .dropdown_menu(move |menu, _, _| {
                let form = form.clone();
                let choices: Vec<_> = choices
                    .iter()
                    .map(|(id, name)| (Some(*id), name.clone()))
                    .collect();
                choose(menu, &choices, current, move |chat, _, cx| {
                    // An error means the dialog closed.
                    _ = form.update(cx, |form, cx| {
                        form.chat = chat;
                        cx.notify();
                    });
                })
            });
        let problem = self.problem.map(|problem| match problem {
            AppProblem::NoName => "app.name_missing",
            AppProblem::LongName => "app.name_long",
            AppProblem::NoChannel => "app.channel_missing",
            AppProblem::NotAllowed => "app.not_allowed",
        });
        let [_, hint, _] = words(self.service);
        v_flex()
            .pt_2()
            .gap_4()
            .child(
                h_flex()
                    .gap_3()
                    .child(IconTile::new(
                        service_icon(self.service),
                        robot_tint(cx),
                        2.25,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .type_row()
                            .text_color(muted)
                            .child(hint),
                    ),
            )
            .child(Input::new(&self.name).large().aria_label(text("app.name")))
            .child(
                h_flex()
                    .gap_3()
                    .type_row()
                    .child(
                        div()
                            .flex_none()
                            .w(rems(6.))
                            .text_color(muted)
                            .child(text("app.channel")),
                    )
                    .child(chat),
            )
            .children(problem.map(|words| {
                div()
                    .id("app-problem")
                    .test_support()
                    .role(Role::Alert)
                    .type_meta()
                    .text_color(danger)
                    .child(text(words))
            }))
            .child(
                div()
                    .type_meta()
                    .text_color(muted)
                    .child(text("app.only_example")),
            )
    }
}

/// A message as the service would send it.
pub struct SampleForm {
    body: Entity<TextareaState>,
    /// Only a webhook has one.
    address: Option<SharedString>,
    is_missing: bool,
}

impl SampleForm {
    pub fn new(
        service: Service,
        address: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let [_, _, sample] = words(service);
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .default_value(sample)
        });
        Self {
            body,
            address,
            is_missing: false,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.body.update(cx, |body, cx| body.focus(window, cx));
    }

    /// `None` if there is nothing to send, which the form says.
    pub fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<SharedString> {
        let body = self.body.read(cx).value();
        self.is_missing = body.trim().is_empty();
        if self.is_missing {
            self.focus(window, cx);
            cx.notify();
            return None;
        }
        Some(body)
    }
}

impl Render for SampleForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        v_flex()
            .pt_2()
            .gap_4()
            .children(self.address.clone().map(|address| {
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .type_meta()
                            .text_color(muted)
                            .child(text("app.address")),
                    )
                    .child(div().type_row().child(address))
            }))
            .child(Textarea::new(&self.body).aria_label(text("app.sample")))
            .when(self.is_missing, |form| {
                form.child(
                    div()
                        .id("app-problem")
                        .test_support()
                        .role(Role::Alert)
                        .type_meta()
                        .text_color(danger)
                        .child(text("app.sample_missing")),
                )
            })
            .child(
                div()
                    .type_meta()
                    .text_color(muted)
                    .child(text("app.sample_hint")),
            )
    }
}
