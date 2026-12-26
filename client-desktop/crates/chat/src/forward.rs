use std::{cmp::Reverse, ops::Range};

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems, uniform_list,
};
use inupm_domain::{
    Destination, DocId, FilePlace, Member, Query, Quote, SharedDoc, TaskId, Workspace,
};
use inupm_ui::{
    PersonToken, TokenSize, TypeScale, conversation_tile, files::FileGroup, member_count, text,
};

use crate::{
    DocSlip, NextChoice, PICK_CONTEXT, PickChoice, PreviousChoice, QuoteCard, TaskSlip,
    pick_list::{PickList, pick_row, say_choice},
};

/// What is sent to others.
#[derive(Clone, Debug)]
pub enum Parcel {
    /// It stays the same if the message changes meanwhile.
    Message(Quote),
    Task(TaskId),
    Doc(DocId),
}

/// Where a message or a task goes, and a few words with it.
pub struct ForwardForm {
    workspace: Entity<Workspace>,
    parcel: Parcel,
    field: Entity<InputState>,
    note: Entity<InputState>,
    /// Everywhere it can go.
    places: PickList<Destination>,
    chosen: Option<Destination>,
    /// Someone tried to go on without a destination.
    is_missing: bool,
    _subscriptions: [Subscription; 2],
}

/// How a destination looks in a row.
struct Face {
    portrait: AnyElement,
    name: SharedString,
    detail: SharedString,
}

impl ForwardForm {
    pub fn new(
        workspace: Entity<Workspace>,
        parcel: Parcel,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("forward.find")));
            let note = cx.new(|cx| InputState::new(window, cx).placeholder(text("forward.note")));
            let subscriptions = [
                cx.observe(&workspace, |this: &mut Self, _, cx| this.arrange(cx)),
                cx.subscribe(&field, |this, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.is_missing = false;
                        this.arrange(cx);
                        this.places.restart();
                    }
                }),
            ];
            let mut this = Self {
                workspace,
                parcel,
                field,
                note,
                places: PickList::new(),
                chosen: None,
                is_missing: false,
                _subscriptions: subscriptions,
            };
            this.arrange(cx);
            this
        })
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let field = if self.chosen.is_some() {
            &self.note
        } else {
            &self.field
        };
        field.update(cx, |field, cx| field.focus(window, cx));
    }

    /// What is passed on, where it goes, and the words with it. Without a destination the
    /// form says what is missing.
    pub fn answer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Parcel, Destination, SharedString)> {
        self.is_missing = self.chosen.is_none();
        cx.notify();
        let Some(chosen) = self.chosen else {
            self.focus(window, cx);
            return None;
        };
        Some((self.parcel.clone(), chosen, self.note.read(cx).value()))
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = Query::new(&self.field.read(cx).value());
        let data = self.workspace.read(cx);
        let places: Vec<_> = data.destinations().collect();
        self.chosen = self.chosen.filter(|chosen| places.contains(chosen));
        let found = if query.is_empty() {
            places
        } else {
            let scored = places.into_iter().filter_map(|to| {
                let score = match to {
                    Destination::Conversation(id) => data.score(data.conversation(id)?, &query),
                    Destination::Member(id) => query.score(&data.member(id)?.name),
                };
                Some((score?, to))
            });
            let mut scored: Vec<_> = scored.collect();
            scored.sort_by_key(|(score, _)| Reverse(*score));
            scored.into_iter().map(|(_, to)| to).collect()
        };
        self.places.fill(found);
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.places.step(forward);
        cx.notify();
    }

    fn choose(&mut self, to: Option<Destination>, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = to;
        self.is_missing = false;
        self.focus(window, cx);
        cx.notify();
    }

    fn face(&self, to: Destination, cx: &App) -> Option<Face> {
        let data = self.workspace.read(cx);
        let person = |member: &Member| Face {
            portrait: PersonToken::new(member)
                .size(TokenSize::Medium)
                .into_any_element(),
            name: (&member.name).into(),
            detail: (&member.role).into(),
        };
        match to {
            Destination::Member(id) => data.member(id).map(person),
            Destination::Conversation(id) => {
                let chat = data.conversation(id)?;
                Some(data.other_person(chat).map_or_else(
                    || Face {
                        portrait: conversation_tile(chat, 2., cx).into_any_element(),
                        name: (&chat.name).into(),
                        detail: member_count(chat),
                    },
                    person,
                ))
            }
        }
    }

    fn quote_card(&self, quote: &Quote, cx: &App) -> QuoteCard {
        let card = QuoteCard::new(quote, self.workspace.read(cx));
        let Some(source) = quote.source().filter(|_| !quote.files.is_empty()) else {
            return card;
        };
        // The dialog shows only what is sent, not the pictures large.
        let place = FilePlace::Message(source);
        card.files(FileGroup::new(&self.workspace, place, &quote.files, |_, _, _, _| {}).quiet())
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = uniform_list(
            "destinations",
            self.places.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|ix| this.render_row(ix, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.places.scroll())
        .size_full();
        self.places.frame(
            "destination-list",
            text("forward.to"),
            rows.into_any_element(),
        )
    }

    fn render_row(&self, ix: usize, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let to = self.places.get(ix)?;
        let face = self.face(to, cx)?;
        let id = match to {
            Destination::Conversation(id) => ("forward-to", id.0),
            Destination::Member(id) => ("forward-to-person", id.0),
        };
        Some(
            pick_row(id, face.label(), self.places.is_active(ix), cx)
                .test_support()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.places.activate(ix);
                    this.choose(Some(to), window, cx);
                }))
                .child(face.render(cx)),
        )
    }

    fn render_chosen(&self, to: Destination, cx: &Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .id("chosen-destination")
            .test_support()
            .h_12()
            .pl_3()
            .pr_2()
            .gap_2()
            .rounded(rems(0.75))
            .bg(cx.theme().muted)
            .children(self.face(to, cx).map(|face| face.render(cx)))
            .child(
                Button::new("change-destination")
                    .ghost()
                    .label(text("forward.change"))
                    .on_click(cx.listener(|this, _, window, cx| this.choose(None, window, cx))),
            )
    }

    fn render_search(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let active = self.places.active();
        let active = active.and_then(|to| self.face(to, cx));
        let choice = active.map_or_default(|face| face.label());
        v_flex()
            .relative()
            .gap_3()
            .key_context(PICK_CONTEXT)
            .on_action(cx.listener(|this, _: &NextChoice, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousChoice, _, cx| this.step(false, cx)))
            .on_action(cx.listener(
                |this, _: &PickChoice, window, cx| match this.places.active() {
                    Some(to) => this.choose(Some(to), window, cx),
                    None => cx.propagate(),
                },
            ))
            .child(
                Input::new(&self.field)
                    .large()
                    .aria_label(text("forward.find"))
                    .prefix(Icon::new(IconName::Search).small().text_color(muted)),
            )
            .when(self.is_missing, |search| {
                search.child(
                    div()
                        .type_meta()
                        .text_color(danger)
                        .child(text("forward.missing")),
                )
            })
            .child(say_choice("destination-choice", choice))
            .map(|search| {
                if self.places.is_empty() {
                    search.child(
                        div()
                            .px_2()
                            .py_3()
                            .type_row()
                            .text_color(muted)
                            .child(text("forward.nothing")),
                    )
                } else {
                    search.child(self.render_list(cx))
                }
            })
    }
}

impl Face {
    fn label(&self) -> SharedString {
        format!("{}, {}", self.name, self.detail).into()
    }

    fn render(self, cx: &App) -> impl IntoElement + use<> {
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(self.portrait)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .type_row()
                    .child(self.name),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(rems(10.))
                    .truncate()
                    .type_meta()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.detail),
            )
    }
}

impl Render for ForwardForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.workspace.read(cx);
        let (card, warning) = match &self.parcel {
            Parcel::Message(quote) => (
                Some(self.quote_card(quote, cx).into_any_element()),
                data.is_from_private(quote).then_some("forward.private"),
            ),
            Parcel::Task(id) => {
                let slip = data.task(*id).map(|task| {
                    let owner = data.member(task.owner);
                    TaskSlip::new(task, owner, data).into_any_element()
                });
                (slip, None)
            }
            Parcel::Doc(id) => {
                let doc = data.doc(*id).map(|doc| SharedDoc {
                    id: *id,
                    title: doc.title().clone(),
                });
                let slip = doc.map(|doc| DocSlip::new(&doc, data).into_any_element());
                (slip, data.is_doc_private(*id).then_some("doc.private"))
            }
        };
        let muted = cx.theme().muted_foreground;
        let end = match self.chosen {
            None => self.render_search(cx).into_any_element(),
            Some(to) => v_flex()
                .gap_3()
                .child(self.render_chosen(to, cx))
                .child(
                    Input::new(&self.note)
                        .large()
                        .aria_label(text("forward.note")),
                )
                .into_any_element(),
        };
        v_flex()
            .gap_4()
            .child(
                // A long message must not push the fields out of the window.
                div()
                    .id("parcel")
                    .test_support()
                    .max_h(rems(13.))
                    .overflow_y_scroll()
                    .children(card),
            )
            .children(warning.map(|words| div().type_meta().text_color(muted).child(text(words))))
            .child(end)
    }
}
