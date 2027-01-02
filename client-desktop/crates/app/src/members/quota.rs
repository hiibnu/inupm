//! The form that says how many days of annual leave someone has in a year.

use std::rc::Rc;

use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    base::input::InputEvent,
    component::{
        ActiveTheme, Sizable,
        input::{Input, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
};
use inupm_domain::{MemberId, Workspace};
use inupm_protocol::limits;
use inupm_ui::{TypeScale, text, text_with};

use crate::shell::Form;

struct QuotaForm {
    field: Entity<InputState>,
    /// Someone tried to go on with something else than a number of days.
    is_wrong: bool,
    _subscription: Subscription,
}

pub(super) fn open_quota<V: 'static>(
    workspace: &Entity<Workspace>,
    member: MemberId,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let data = workspace.read(cx);
    let name = data.member(member).map_or_default(|it| it.name.to_string());
    let days = data.leave_quota(member).to_string();
    let form = cx.new(|cx| {
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx).default_value(days);
            // Typing replaces the old number.
            field.select_all(window, cx);
            field
        });
        QuotaForm {
            _subscription: cx.subscribe(&field, |this: &mut QuotaForm, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.is_wrong = false;
                    cx.notify();
                }
            }),
            field,
            is_wrong: false,
        }
    });
    let (field, workspace) = (form.read(cx).field.clone(), workspace.clone());
    Form {
        title: text_with("member.quota_title", "name", &name),
        confirm: "chat.save",
        body: form.clone().into(),
        focus: Box::new(move |window, cx| {
            field.update(cx, |field, cx| field.focus(window, cx));
        }),
        submit: Rc::new(move |_, cx| {
            let Some(days) = form.update(cx, QuotaForm::days) else {
                return false;
            };
            workspace.update(cx, |workspace, cx| {
                if workspace.set_leave_quota(member, days) {
                    cx.notify();
                }
            });
            true
        }),
    }
    .open(window, cx);
}

impl QuotaForm {
    fn days(&mut self, cx: &mut Context<Self>) -> Option<u32> {
        let typed = self.field.read(cx).value().trim().parse();
        let days = typed.ok().filter(|it| *it <= limits::LEAVE_QUOTA);
        self.is_wrong = days.is_none();
        cx.notify();
        days
    }
}

impl Render for QuotaForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let usual = limits::ANNUAL_LEAVE.to_string();
        let most = limits::LEAVE_QUOTA.to_string();
        let theme = cx.theme();
        v_flex()
            .pt_2()
            .gap_1p5()
            .child(
                Input::new(&self.field)
                    .large()
                    .aria_label(text("member.quota_days")),
            )
            .when(self.is_wrong, |form| {
                form.child(
                    div()
                        .id("quota-problem")
                        .test_support()
                        .role(Role::Alert)
                        .type_meta()
                        .text_color(theme.danger)
                        .child(text_with("member.quota_wrong", "most", &most)),
                )
            })
            .child(
                div()
                    .type_meta()
                    .text_color(theme.muted_foreground)
                    .child(text_with("member.quota_hint", "usual", &usual)),
            )
    }
}
