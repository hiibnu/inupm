use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Message, MessageId, Moment, Query, Workspace};
use inupm_ui::{
    Actor, Reach, TokenSize, Tools, TypeScale, app_tokens, date_label, files::FileGroup,
    moment_label, text,
};

use crate::{MessageText, QuoteCard};

/// Widest comfortable line of prose, about 90 characters.
const READING_WIDTH: f32 = 46.;
/// Width of the portrait column.
pub(crate) const LANE: f32 = 2.75;

/// How a search shows in a message.
#[derive(Clone, Default)]
pub struct Found {
    /// Words to mark.
    pub words: Option<Rc<Query>>,
    /// Whether this is the message someone was taken to.
    pub is_target: bool,
}

/// Something people did with a message, shown above it.
pub struct Mark {
    pub icon: AppIcon,
    pub label: SharedString,
}

/// One message. The token lane and the text edge stay fixed whether or not the
/// row opens a new group.
#[derive(IntoElement)]
pub struct MessageRow {
    id: MessageId,
    sender: Option<Actor>,
    time: SharedString,
    day: Option<SharedString>,
    /// `None` if something else says it all.
    body: Option<MessageText>,
    is_own: bool,
    is_edited: bool,
    is_deleted: bool,
    found: Found,
    marks: Vec<Mark>,
    quote: Option<QuoteCard>,
    files: Option<FileGroup>,
    toolbar: Option<AnyElement>,
    editor: Option<AnyElement>,
    reactions: Option<AnyElement>,
    below: Vec<AnyElement>,
}

impl MessageRow {
    pub fn new(message: &Message, data: &Workspace) -> Self {
        Self {
            id: message.id,
            sender: None,
            time: moment_label(message.at),
            day: None,
            body: (!message.body.is_empty() || !message.brings_something())
                .then(|| MessageText::new(&message.body, data)),
            is_own: false,
            is_edited: message.is_edited,
            is_deleted: message.is_deleted,
            found: Found::default(),
            marks: Vec::new(),
            quote: None,
            files: None,
            toolbar: None,
            editor: None,
            reactions: None,
            below: Vec::new(),
        }
    }

    /// Shows who wrote the message. Used for the first message of a group.
    pub fn sender(mut self, sender: Actor) -> Self {
        self.sender = Some(sender);
        self
    }

    /// Names the day too, where no line between the days does. Today needs none.
    pub fn dated(mut self, at: Moment, now: Moment) -> Self {
        if at.day() != now.day() {
            self.day = Some(date_label(at, now));
        }
        self
    }

    pub fn own(mut self, is_own: bool) -> Self {
        self.is_own = is_own;
        self
    }

    /// What a search has to do with this message.
    pub fn found(mut self, found: Found) -> Self {
        self.found = found;
        self
    }

    pub fn marks(mut self, marks: Vec<Mark>) -> Self {
        self.marks = marks;
        self
    }

    /// The message this one passes on.
    pub fn quote(mut self, quote: QuoteCard) -> Self {
        self.quote = Some(quote);
        self
    }

    /// Its own files, right below the text.
    pub fn files(mut self, files: FileGroup) -> Self {
        self.files = Some(files);
        self
    }

    /// Controls that appear under the pointer or with the keyboard.
    pub fn toolbar(mut self, toolbar: impl IntoElement) -> Self {
        self.toolbar = Some(toolbar.into_any_element());
        self
    }

    /// Takes the place of the text while someone changes it.
    pub fn editor(mut self, editor: impl IntoElement) -> Self {
        self.editor = Some(editor.into_any_element());
        self
    }

    pub fn reactions(mut self, reactions: impl IntoElement) -> Self {
        self.reactions = Some(reactions.into_any_element());
        self
    }

    pub fn below(mut self, element: impl IntoElement) -> Self {
        self.below.push(element.into_any_element());
        self
    }
}

impl RenderOnce for MessageRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let group = SharedString::from(format!("message-{}", self.id.0));
        let starts_group = self.sender.is_some();
        let (lane, heading) = render_sender(
            self.sender,
            self.id,
            (self.day, self.time),
            group.clone(),
            cx,
        );
        let found = self.found;
        let has_words = self.body.is_some() || self.editor.is_some();
        let quote = self.quote.map(|quote| {
            let is_target = found.is_target && self.body.is_none();
            quote.found(Found {
                is_target,
                ..found.clone()
            })
        });
        let files = self.files.map(|files| {
            // Without a text, the ring of a search goes around the files.
            let is_target = found.is_target && self.body.is_none();
            div()
                .w_full()
                .when(has_words, Styled::pt_2)
                .when(is_target, |block| {
                    block
                        .p_1()
                        .rounded(rems(1.125))
                        .border_2()
                        .border_color(cx.theme().ring)
                })
                .child(files)
        });
        let content = match (self.editor, self.body) {
            (Some(editor), _) => Some(editor),
            _ if self.is_deleted => Some(deleted(cx).into_any_element()),
            (None, body) => body.map(|body| {
                let text = body
                    .note(self.is_edited.then(|| text("chat.edited")))
                    .find(found.words);
                block(text, self.is_own, found.is_target, starts_group, cx).into_any_element()
            }),
        };

        let marks = render_marks(self.marks, cx);
        h_flex()
            .group(group.clone())
            .relative()
            .w_full()
            .items_start()
            .gap_3()
            .px_6()
            .py(rems(0.1875))
            .when(starts_group, Styled::pt_5)
            .child(lane)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .max_w(rems(READING_WIDTH))
                    .items_start()
                    .children(heading)
                    .children(marks)
                    .children(content)
                    .children(files)
                    .children(quote.map(|quote| {
                        div()
                            .max_w_full()
                            .when(has_words, Styled::pt_2)
                            .child(quote)
                    }))
                    .children(self.reactions.map(|row| div().w_full().pt_1p5().child(row)))
                    .children(
                        self.below
                            .into_iter()
                            .map(|element| div().w_full().pt_2().child(element)),
                    ),
            )
            .when_some(self.toolbar, |row, toolbar| {
                row.child(
                    div()
                        .absolute()
                        .top(rems(if starts_group { 1.125 } else { 0.375 }))
                        .right_6()
                        .child(Tools::new(
                            SharedString::from(format!("{group}-toolbar")),
                            group,
                            toolbar,
                        )),
                )
            })
    }
}

/// Such as "Kemarin · 16.05", in the words of a quoted message.
fn with_day(day: Option<SharedString>, time: SharedString) -> SharedString {
    match day {
        Some(day) => format!("{day} · {time}").into(),
        None => time,
    }
}

/// The portrait column, and the line above the text when a group starts.
fn render_sender(
    sender: Option<Actor>,
    message: MessageId,
    (day, time): (Option<SharedString>, SharedString),
    group: SharedString,
    cx: &App,
) -> (Div, Option<Div>) {
    let lane = div().flex().flex_none().justify_center().w(rems(LANE));
    let clock = div()
        .type_meta()
        .tabular()
        .text_color(cx.theme().muted_foreground);
    match sender {
        Some(sender) => (
            lane.child(sender.link(
                ("face", message.0),
                Reach::Pointer,
                sender.token(TokenSize::Large),
                cx,
            )),
            Some(
                h_flex()
                    .gap_2()
                    .mb_1p5()
                    .child(
                        sender
                            .link(("sender", message.0), Reach::Pointer, sender.name(), cx)
                            .type_row()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .children(sender.kind().map(|kind| robot_mark(kind, cx)))
                    .child(clock.pt_px().child(with_day(day, time))),
            ),
        ),
        None => (
            lane.child(
                clock
                    .type_micro()
                    .pt(rems(0.9375))
                    .invisible()
                    .group_hover(group, Styled::visible)
                    .child(time),
            ),
            None,
        ),
    }
}

/// Says that the author is no person.
fn robot_mark(kind: SharedString, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    div()
        .flex_none()
        .px_1p5()
        .py_px()
        .rounded(rems(0.375))
        .border_1()
        .border_color(theme.border)
        .type_micro()
        .text_color(theme.muted_foreground)
        .child(kind)
}

fn render_marks(marks: Vec<Mark>, cx: &App) -> Option<impl IntoElement + use<>> {
    let ink = cx.theme().muted_foreground;
    (!marks.is_empty()).then(|| {
        h_flex()
            .flex_wrap()
            .gap_x_3()
            .pb_1p5()
            .type_meta()
            .text_color(ink)
            .children(marks.into_iter().map(|mark| {
                h_flex()
                    .gap_1()
                    .child(Icon::new(mark.icon).xsmall())
                    .child(mark.label)
            }))
    })
}

/// The text on its rounded surface.
fn block(
    text: MessageText,
    is_own: bool,
    is_target: bool,
    starts_group: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let tokens = app_tokens(cx);
    let shape = move |block: Div| {
        block
            .rounded(rems(1.))
            .when(starts_group, |block| block.rounded_tl(rems(0.375)))
    };
    shape(div())
        .relative()
        .max_w_full()
        .px_4()
        .py(rems(0.6875))
        .bg(if is_own {
            tokens.own_message
        } else {
            theme.muted
        })
        .child(text)
        .when(is_target, |block| {
            // Laid over the block, so the text does not move.
            block.child(
                shape(div())
                    .absolute()
                    .inset_0()
                    .border_2()
                    .border_color(theme.ring),
            )
        })
}

/// What is left of a message that other people replied to.
fn deleted(cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    div()
        .px_4()
        .py(rems(0.6875))
        .rounded(rems(1.))
        .border_1()
        .border_color(theme.border)
        .type_message()
        .text_color(theme.muted_foreground)
        .child(text("chat.deleted_place"))
}

#[cfg(test)]
mod tests {
    use inupm_domain::mock;

    use super::*;

    #[test]
    fn only_a_message_of_another_day_names_its_day() {
        let data = mock::workspace();
        let now = data.now();
        let messages = data.conversations().iter().flat_map(|chat| &chat.messages);
        let (today, before): (Vec<_>, Vec<_>) =
            messages.partition(|message| message.at.day() == now.day());
        let label = |message: &Message| {
            let row = MessageRow::new(message, &data).dated(message.at, now);
            with_day(row.day, row.time)
        };
        assert_eq!(label(today[0]), moment_label(today[0].at));
        let yesterday = label(before[0]);
        assert!(yesterday.starts_with(&*date_label(before[0].at, now)));
        assert!(yesterday.ends_with(&*moment_label(before[0].at)));
    }
}
