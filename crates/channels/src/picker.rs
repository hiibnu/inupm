use std::{cmp::Reverse, ops::Range};

use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    UniformListScrollHandle, Window,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        live_region::LiveRegion,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems, uniform_list,
};
use inupm_domain::{Member, MemberId, Query, Workspace};
use inupm_ui::{PersonToken, TokenSize, TypeScale, text, text_with};

use crate::{NextPerson, PICKER_CONTEXT, PickPerson, PreviousPerson, RemoveLastPerson};

const ROW: f32 = 2.75;
/// Rows on screen before the list scrolls.
const SHOWN: usize = 6;

/// What the choice is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    /// At least one person.
    Someone,
    /// Nobody is fine, and the list appears only for what someone types.
    Optional,
    /// Replaces an earlier choice, so it can be nobody or yourself.
    Edit,
}

/// Chooses people by name. The keyboard stays in the field: arrows move
/// through the list and Enter picks.
pub struct PeoplePicker {
    workspace: Entity<Workspace>,
    field: Entity<InputState>,
    placeholder: &'static str,
    /// People who cannot be chosen, such as those already there.
    without: Vec<MemberId>,
    need: Need,
    /// Someone tried to go on without anyone.
    is_missing: bool,
    picked: Vec<MemberId>,
    /// Who fits, the best first.
    found: Vec<MemberId>,
    active: usize,
    /// The arrows chose a row since the last pick.
    has_stepped: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl PeoplePicker {
    pub fn new(
        workspace: Entity<Workspace>,
        without: Vec<MemberId>,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text(placeholder)));
        let subscriptions = [
            cx.observe(&workspace, |this, _, cx| this.arrange(cx)),
            cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.start_over(cx);
                }
            }),
        ];
        let mut this = Self {
            workspace,
            field,
            placeholder,
            without,
            need: Need::Someone,
            is_missing: false,
            picked: Vec::new(),
            found: Vec::new(),
            active: 0,
            has_stepped: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.arrange(cx);
        this
    }

    /// For a form where choosing people is optional and has little room.
    pub fn compact(mut self) -> Self {
        self.need = Need::Optional;
        self
    }

    /// Starts from people chosen earlier. The current member can be one of them,
    /// and nobody is an answer too.
    pub fn starting_with(mut self, picked: Vec<MemberId>, cx: &mut Context<Self>) -> Self {
        self.picked = picked;
        self.need = Need::Edit;
        self.arrange(cx);
        self
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    pub fn picked(&self) -> &[MemberId] {
        &self.picked
    }

    /// Whoever was chosen. Without anyone the field explains what is missing.
    pub fn people(&mut self, cx: &mut Context<Self>) -> Option<Vec<MemberId>> {
        self.is_missing = self.need == Need::Someone && self.picked.is_empty();
        cx.notify();
        (!self.is_missing).then(|| self.picked.clone())
    }

    fn is_blank(&self, cx: &gpui_kit::App) -> bool {
        self.field.read(cx).value().is_empty()
    }

    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.active = 0;
        self.has_stepped = false;
        self.arrange(cx);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = Query::new(&self.field.read(cx).value());
        let data = self.workspace.read(cx);
        let members = data
            .members()
            .iter()
            .filter(|member| self.need == Need::Edit || member.id != data.me())
            .filter(|member| !self.without.contains(&member.id));
        self.found = if query.is_empty() {
            members.map(|member| member.id).collect()
        } else {
            let scored = members.filter_map(|member| Some((query.score(&member.name)?, member.id)));
            let mut scored: Vec<_> = scored.collect();
            scored.sort_by_key(|(score, _)| Reverse(*score));
            scored.into_iter().map(|(_, id)| id).collect()
        };
        self.active = self.active.min(self.found.len().saturating_sub(1));
        cx.notify();
    }

    fn is_list_shown(&self, cx: &gpui_kit::App) -> bool {
        !(self.need == Need::Optional && self.is_blank(cx))
    }

    /// Whether Enter confirms the form instead of picking someone.
    fn is_done(&self, cx: &gpui_kit::App) -> bool {
        self.is_blank(cx)
            && !self.has_stepped
            && (self.need == Need::Optional
                || self.need == Need::Edit
                || !self.picked.is_empty()
                || self.found.is_empty())
    }

    fn pick_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_done(cx) {
            cx.propagate();
        } else if let Some(&id) = self.found.get(self.active) {
            self.toggle(id, window, cx);
        }
    }

    fn toggle(&mut self, id: MemberId, window: &mut Window, cx: &mut Context<Self>) {
        match self.picked.iter().position(|other| *other == id) {
            Some(ix) => {
                self.picked.remove(ix);
            }
            None => self.picked.push(id),
        }
        self.is_missing = false;
        self.has_stepped = false;
        if !self.is_blank(cx) {
            self.field
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.start_over(cx);
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.found.is_empty() || !self.is_list_shown(cx) {
            return;
        }
        let last = self.found.len() - 1;
        // With nothing marked the first arrow shows the row, unless it was just
        // picked.
        let is_waiting = self.is_done(cx) && !self.picked.contains(&self.found[self.active]);
        self.active = match (is_waiting, forward) {
            (true, _) => self.active,
            (false, true) => (self.active + 1).min(last),
            (false, false) => self.active.saturating_sub(1),
        };
        self.has_stepped = true;
        self.scroll
            .scroll_to_item(self.active, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn remove_last(&mut self, cx: &mut Context<Self>) {
        if self.is_blank(cx) && self.picked.pop().is_some() {
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    fn render_picked(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.picked.is_empty() {
            return None;
        }
        let data = self.workspace.read(cx);
        let chips = self.picked.iter().filter_map(|id| data.member(*id));
        let chips = chips.map(|member| {
            let id = member.id;
            h_flex()
                .h_8()
                .pl_1()
                .pr_0p5()
                .gap_1p5()
                .rounded_full()
                .bg(cx.theme().muted)
                .type_meta()
                .child(PersonToken::new(member).size(TokenSize::Small))
                .child(member.first_name().to_owned())
                .child(
                    Button::new(("remove-person", id.0))
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .icon(IconName::Close)
                        .accessibility_label(text_with("channel.remove", "name", &member.name))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle(id, window, cx);
                        })),
                )
        });
        Some(h_flex().flex_wrap().gap_1p5().children(chips))
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = uniform_list(
            "people",
            self.found.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|ix| this.render_row(ix, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let count = u16::try_from(self.found.len().min(SHOWN)).unwrap_or(0);
        div()
            .id("people-list")
            .role(Role::ListBox)
            .aria_label(text("channel.people"))
            .relative()
            .h(rems(ROW * f32::from(count)))
            .child(rows)
            .vertical_scrollbar(&self.scroll)
    }

    fn render_row(&self, ix: usize, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let id = *self.found.get(ix)?;
        let member = self.workspace.read(cx).member(id)?;
        let is_picked = self.picked.contains(&id);
        let is_active = ix == self.active && !self.is_done(cx);
        let theme = cx.theme();
        let hover = theme.list_hover;
        Some(
            h_flex()
                .id(("person", id.0))
                .test_support()
                .role(Role::ListBoxOption)
                .aria_label(row_label(member))
                .aria_selected(is_picked)
                .w_full()
                .h(rems(ROW))
                .px_2()
                .gap_3()
                .rounded(rems(0.75))
                .cursor_pointer()
                .map(|row| {
                    if is_active {
                        row.bg(theme.list_active)
                    } else {
                        row.hover(move |style| style.bg(hover))
                    }
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The arrows go on from here.
                    this.active = ix;
                    this.toggle(id, window, cx);
                }))
                .child(PersonToken::new(member).size(TokenSize::Medium))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .type_row()
                        .child(SharedString::from(&member.name)),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(rems(10.))
                        .truncate()
                        .type_meta()
                        .text_color(theme.muted_foreground)
                        .child(SharedString::from(&member.role)),
                )
                .child(div().flex_none().size_4().when(is_picked, |mark| {
                    mark.child(Icon::new(IconName::Check).small().text_color(theme.link))
                })),
        )
    }

    /// The keyboard stays in the field, so a reader has to be told which row it
    /// is on.
    fn render_choice(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let active = self.found.get(self.active);
        let active = active.filter(|_| !self.is_done(cx) && self.is_list_shown(cx));
        let member = active.and_then(|id| data.member(*id));
        LiveRegion::new("person-choice", member.map_or_default(row_label))
            .absolute()
            .size_0()
            .overflow_hidden()
    }
}

fn row_label(member: &Member) -> SharedString {
    format!("{}, {}", member.name, member.role).into()
}

impl Render for PeoplePicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let is_list_shown = self.is_list_shown(cx);
        let is_empty = self.found.is_empty();
        v_flex()
            .relative()
            .gap_3()
            .key_context(PICKER_CONTEXT)
            .on_action(cx.listener(|this, _: &NextPerson, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousPerson, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &PickPerson, window, cx| {
                this.pick_active(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RemoveLastPerson, _, cx| this.remove_last(cx)))
            .children(self.render_picked(cx))
            .child(
                Input::new(&self.field)
                    .large()
                    .aria_label(text(self.placeholder))
                    .prefix(Icon::new(IconName::Search).small().text_color(muted)),
            )
            .when(self.is_missing, |picker| {
                picker.child(
                    div()
                        .type_meta()
                        .text_color(cx.theme().danger)
                        .child(text("channel.people_missing")),
                )
            })
            .child(self.render_choice(cx))
            .when(is_list_shown && !is_empty, |picker| {
                picker.child(self.render_list(cx))
            })
            .when(is_list_shown && is_empty, |picker| {
                let reason = if self.is_blank(cx) {
                    "channel.everyone_is_in"
                } else {
                    "channel.nobody_found"
                };
                picker.child(
                    div()
                        .px_2()
                        .py_3()
                        .type_row()
                        .text_color(muted)
                        .child(text(reason)),
                )
            })
    }
}
