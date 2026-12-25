use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, IntoElement, ParentElement, SharedString, Styled,
    Window,
    component::{
        ActiveTheme, Disableable,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        v_flex,
    },
    div, rems,
};
use inupm_domain::{Moment, Presence, Workspace};
use inupm_ui::{PresenceDot, TypeScale, presence_label, soft_input, text, until_label};

use crate::{
    SettingsEvent, SettingsView,
    controls::{block, framed, note, option, segments, set},
};

/// How long a status stays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    HalfHour,
    #[default]
    Hour,
    Today,
    /// A time that was picked.
    Until(Moment),
    Open,
}

impl Span {
    const ALL: [Self; 4] = [Self::HalfHour, Self::Hour, Self::Today, Self::Open];

    fn key(self) -> &'static str {
        match self {
            Self::HalfHour => "settings.span_half_hour",
            Self::Hour => "settings.span_hour",
            Self::Today => "settings.span_today",
            Self::Until(_) => "settings.span_until",
            Self::Open => "settings.span_open",
        }
    }

    pub fn end(self, now: Moment) -> Option<Moment> {
        match self {
            Self::HalfHour => Some(now.plus_minutes(30)),
            Self::Hour => Some(now.plus_minutes(60)),
            Self::Today => Some(Moment::new(now.day() + 1, 0, 0)),
            Self::Until(until) => Some(until),
            Self::Open => None,
        }
    }
}

/// Locale key and usual length.
const SUGGESTIONS: [(&str, Span); 4] = [
    ("settings.suggest_meeting", Span::Hour),
    ("settings.suggest_lunch", Span::Hour),
    ("settings.suggest_focus", Span::Hour),
    ("settings.suggest_leave", Span::Open),
];

pub fn render(
    workspace: &Entity<Workspace>,
    input: &Entity<InputState>,
    span: Span,
    cx: &Context<SettingsView>,
) -> AnyElement {
    let data = workspace.read(cx);
    let Some(me) = data.member(data.me()) else {
        return div().into_any_element();
    };
    let presence = set("presence", text("settings.presence"))
        .flex()
        .flex_col()
        .gap_1()
        .children(
            Presence::OWN
                .into_iter()
                .map(|presence| presence_row(presence, presence == me.presence, workspace, cx)),
        );
    v_flex()
        .gap_10()
        .child(block("settings.presence", Some("settings.presence_hint"), cx).child(presence))
        .child(
            block("settings.status", Some("settings.status_hint"), cx)
                .children(current(data, cx))
                .child(editor(input, span, data.now(), cx)),
        )
        .into_any_element()
}

fn presence_row(
    presence: Presence,
    is_chosen: bool,
    workspace: &Entity<Workspace>,
    cx: &App,
) -> impl IntoElement + use<> {
    let workspace = workspace.clone();
    let code = match presence {
        Presence::Open => "open",
        Presence::Focusing => "focusing",
        Presence::InConversation => "in_conversation",
        Presence::Away | Presence::Offline => "away",
    };
    let option = option(
        SharedString::from(format!("presence-{code}")),
        presence_label(presence),
        is_chosen,
        move |_, _, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.set_my_presence(presence);
                cx.notify();
            });
        },
    );
    framed(option, is_chosen, cx)
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .rounded(rems(1.))
        .child(PresenceDot::new(presence).size(0.875))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().type_row().child(presence_label(presence)))
                .child(note(text(&format!("settings.presence_{code}")), cx)),
        )
}

/// The status others see now.
fn current(data: &Workspace, cx: &Context<SettingsView>) -> Option<impl IntoElement + use<>> {
    let status = data.status(data.me())?;
    let until = status.until.map_or_else(
        || text("settings.span_open"),
        |until| until_label(until, data.now()),
    );
    Some(
        h_flex()
            .px_4()
            .py_3()
            .gap_4()
            .rounded(rems(1.))
            .bg(cx.theme().muted)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .type_row()
                            .truncate()
                            .child(SharedString::from(&status.text)),
                    )
                    .child(note(until, cx).tabular()),
            )
            .child(
                Button::new("clear-status")
                    .outline()
                    .label(text("settings.status_clear"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.clear_status(window, cx);
                    })),
            ),
    )
}

/// Asks for any other end, and says which one was picked.
fn pick_button(span: Span, now: Moment, cx: &Context<SettingsView>) -> impl IntoElement + use<> {
    let picked = match span {
        Span::Until(until) => Some(until_label(until, now)),
        _ => None,
    };
    let theme = cx.theme();
    Button::new("settings.span_until")
        .outline()
        .border_color(if picked.is_some() {
            theme.link
        } else {
            theme.border
        })
        .label(picked.unwrap_or_else(|| text("settings.span_until")))
        .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
            cx.emit(SettingsEvent::PickStatusEnd(event.position()));
        }))
}

fn editor(
    input: &Entity<InputState>,
    span: Span,
    now: Moment,
    cx: &Context<SettingsView>,
) -> impl IntoElement + use<> {
    let suggestions = SUGGESTIONS.into_iter().map(|(key, span)| {
        Button::new(key)
            .outline()
            .label(text(key))
            .on_click(cx.listener(move |this, _, window: &mut Window, cx| {
                this.suggest_status(text(key), span, window, cx);
            }))
    });
    let spans: Vec<_> = Span::ALL
        .into_iter()
        .map(|answer| {
            let option = option(
                answer.key(),
                text(answer.key()),
                answer == span,
                cx.listener(move |this, _, _, cx| this.set_span(answer, cx)),
            );
            (option, text(answer.key()), answer == span)
        })
        .collect();
    let is_empty = input.read(cx).value().trim().is_empty();
    let set = Button::new("set-status")
        .label(text("settings.status_set"))
        .disabled(is_empty)
        .on_click(cx.listener(|this, _, window, cx| this.set_status(window, cx)));
    v_flex()
        .gap_4()
        .child(soft_input(input, cx).aria_label(text("settings.status")))
        .child(h_flex().flex_wrap().gap_2().children(suggestions))
        .child(
            h_flex()
                .flex_wrap()
                .justify_between()
                .gap_3()
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(segments("status-span", text("settings.span"), spans, cx))
                        .child(pick_button(span, now, cx)),
                )
                // Filled only once there is something to tell.
                .child(if is_empty {
                    set.secondary()
                } else {
                    set.primary()
                }),
        )
}
