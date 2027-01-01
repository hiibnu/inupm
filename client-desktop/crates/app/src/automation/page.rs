//! Every rule in the places that the current member knows, and a few ready ones
//! to begin with.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::DropdownMenu,
        scroll::ScrollableElement,
        switch::Switch,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{ConversationId, Permission, ProjectId, Rule, RuleHome, RuleId, Workspace};
use inupm_ui::{
    Choices, Chosen, FILTER_VALUE, IconTile, Marks, Returns, Sight, StartRing, TypeScale,
    app_tokens, choose, conversation_tile, filter_button, robot_tint, text, text_count, text_with,
    when_label,
};

use super::{
    recipes::Recipe,
    words::{home_name, rest_words, rule_sentence},
};
use crate::{
    pages::{
        self, DeleteEntry, EditEntry, NewEntry, OpenEntry, PeekEntry, RULES_CONTEXT, SelectNext,
        SelectPrevious,
    },
    reveal::keep_in_sight,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesEvent {
    /// Show the rule. `focus` moves the keyboard there too.
    Open {
        rule: RuleId,
        focus: bool,
    },
    /// Show the rule, or hide it when it is already shown.
    Peek(RuleId),
    /// The selection moved. An open panel should follow.
    Selected(RuleId),
    New,
    Start(Recipe),
    Edit(RuleId),
    Delete(RuleId),
    Switch(RuleId, bool),
}

pub struct RulesView {
    workspace: Entity<Workspace>,
    /// Shows only the rules of one place.
    place: Option<RuleHome>,
    groups: Vec<(RuleHome, Vec<RuleId>)>,
    selected: Option<RuleId>,
    scroll: ScrollHandle,
    marks: Marks,
    /// The selection moved by key and may be out of sight.
    wants_sight: Rc<Cell<bool>>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<RulesEvent> for RulesView {}

impl Focusable for RulesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Returns for RulesView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        self.marks
            .sight(&self.scroll, self.shown().iter().map(|id| id.0))
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        self.marks
            .return_to(sights, self.shown().iter().map(|id| id.0));
        cx.notify();
    }

    fn chosen(&self, _: &App) -> Chosen {
        let mut chosen = Chosen::default();
        match self.place {
            Some(RuleHome::Channel(id)) => chosen.add("channel", id.0.to_string()),
            Some(RuleHome::Project(id)) => chosen.add("project", id.0.to_string()),
            None => {}
        }
        chosen
    }

    fn choose_again(&mut self, chosen: &Chosen, _: &mut Window, cx: &mut Context<Self>) {
        let id = |name| chosen.get(name)?.parse().ok();
        let data = self.workspace.read(cx);
        let channel = id("channel").map(|id| RuleHome::Channel(ConversationId(id)));
        let project = id("project").map(|id| RuleHome::Project(ProjectId(id)));
        let is_there = |home: &RuleHome| data.sees_rule_home(*home);
        self.place = channel.filter(is_there).or(project.filter(is_there));
        self.arrange(cx);
    }
}

impl RulesView {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |this, _, cx| this.arrange(cx));
        let mut this = Self {
            workspace,
            place: None,
            groups: Vec::new(),
            selected: None,
            scroll: ScrollHandle::new(),
            marks: Marks::default(),
            wants_sight: Rc::default(),
            focus: cx.focus_handle().tab_stop(true),
            _subscription: subscription,
        };
        this.arrange(cx);
        this
    }

    pub fn place(&self) -> Option<RuleHome> {
        self.place
    }

    pub fn selected(&self) -> Option<RuleId> {
        self.selected
    }

    /// Every rule on the page, from top to bottom.
    pub fn shown(&self) -> Vec<RuleId> {
        let groups = self.groups.iter();
        groups.flat_map(|(_, ids)| ids.iter().copied()).collect()
    }

    pub fn show_place(&mut self, place: Option<RuleHome>, cx: &mut Context<Self>) {
        if place != self.place {
            self.place = place;
            self.marks.forget();
        }
        self.arrange(cx);
    }

    /// Selects a rule that someone comes to see.
    pub fn show(&mut self, id: RuleId, cx: &mut Context<Self>) {
        if !self.shown().contains(&id) {
            self.show_place(None, cx);
        }
        self.selected = Some(id);
        self.marks.forget();
        self.wants_sight.set(true);
        cx.notify();
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let before = self.shown();
        let data = self.workspace.read(cx);
        if self.place.is_some_and(|home| !data.sees_rule_home(home)) {
            self.place = None;
            self.marks.forget();
        }
        self.groups.clear();
        for rule in data.rules() {
            let home = rule.plan.home;
            if self.place.is_some_and(|place| place != home) {
                continue;
            }
            match self.groups.iter_mut().find(|group| group.0 == home) {
                Some(group) => group.1.push(rule.id),
                None => self.groups.push((home, vec![rule.id])),
            }
        }
        let now = self.shown();
        self.selected = self.selected.and_then(|id| pages::heir(&before, &now, id));
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.wants_sight.set(true);
        if let Some(id) = pages::neighbour(&self.shown(), self.selected, forward) {
            self.selected = Some(id);
            cx.emit(RulesEvent::Selected(id));
            cx.notify();
        }
    }

    /// Selects the first one, which has the outline while nothing is selected. A
    /// key that cannot be missed asks for a selection instead.
    fn take_start(&mut self, window: &Window) {
        if self.focus.is_focused(window) {
            self.selected = self.selected.or_else(|| self.shown().first().copied());
        }
    }

    /// Sends what a key asks for to the selected rule. A focused button keeps
    /// its keys.
    fn tell(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        event: impl FnOnce(RuleId) -> RulesEvent,
    ) {
        match self.selected.filter(|_| self.focus.is_focused(window)) {
            Some(id) => cx.emit(event(id)),
            None => cx.propagate(),
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let runs = |rule: &&Rule| rule.is_on && data.rule_rest(rule).is_none();
        let count = data.rules().filter(runs).count() as u64;
        let below = if count == 0 {
            text("rule.none_on")
        } else {
            text_count("rule.one_on", "rule.count_on", count)
        };
        let tint = robot_tint(cx);
        let can_make = data.may(Permission::MakeRules);
        pages::header(AppIcon::Workflow, tint, text("rule.page"), below, cx)
            .children(self.render_filter(cx))
            .children(can_make.then(|| {
                Button::new("new-rule")
                    .primary()
                    .large()
                    .icon(IconName::Plus)
                    .label(text("rule.new"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(RulesEvent::New)))
            }))
    }

    /// Chooses the place, once there are rules in more than one.
    fn render_filter(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let data = self.workspace.read(cx);
        let mut places: Choices<Option<RuleHome>> = vec![(None, text("rule.everywhere"))];
        let homes = data.rules().map(|rule| rule.plan.home).chain(self.place);
        for home in homes {
            if !places.iter().any(|place| place.0 == Some(home)) {
                places.push((Some(home), home_name(home, data)));
            }
        }
        if places.len() < 3 && self.place.is_none() {
            return None;
        }
        let mut known = places.iter();
        let value = known.find(|place| place.0 == self.place);
        let value = value.map_or_default(|place| place.1.clone());
        let (view, current) = (cx.weak_entity(), self.place);
        Some(
            filter_button(
                "rule-place",
                AppIcon::ListFilter,
                "rule.in_place",
                value,
                Some(FILTER_VALUE),
                cx,
            )
            .dropdown_menu(move |menu, _, _| {
                let view = view.clone();
                choose(menu, &places, current, move |place, _, cx| {
                    // An error means the window closed.
                    _ = view.update(cx, |view, cx| view.show_place(place, cx));
                })
            }),
        )
    }

    fn render_group(&self, home: RuleHome, ids: &[RuleId], cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let tile = match home {
            RuleHome::Channel(id) => data
                .conversation(id)
                .map(|chat| conversation_tile(chat, 1.5, cx)),
            RuleHome::Project(id) => {
                let tint = app_tokens(cx).pastel(id.0 + 1);
                Some(IconTile::new(Icon::new(AppIcon::FolderKanban), tint, 1.5))
            }
        };
        let name = home_name(home, data);
        let rules: Vec<Rule> = ids
            .iter()
            .filter_map(|id| data.rule(*id).cloned())
            .collect();
        let rows: Vec<_> = rules.iter().map(|it| self.render_row(it, cx)).collect();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .h(rems(2.25))
                    .px_3()
                    .gap_2()
                    .type_row()
                    .children(tile)
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    ),
            )
            .children(rows)
            .into_any_element()
    }

    fn render_row(&self, rule: &Rule, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = rule.id;
        let is_selected = self.selected == Some(id);
        let is_start = self.selected.is_none() && self.shown().first() == Some(&id);
        let sentence = rule_sentence(&rule.plan, data);
        let name = SharedString::from(&rule.plan.name);
        let at = data.runs_of(id).next().map(|run| run.at);
        let rest = rest_words(rule, data).filter(|_| rule.is_on);
        let last = match (rest, at) {
            (Some(rest), _) => rest,
            (None, Some(at)) => text_with("rule.last_run", "time", &when_label(at, data.now())),
            // Only the panel asks a server when it was.
            (None, None) if rule.last_run.is_some() => text("rule.has_run"),
            (None, None) => text("rule.never_ran"),
        };
        let can_change = data.can_make_rules(rule.plan.home);
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let label = text_with("rule.switch", "name", &name);
        let is_on = rule.is_on;
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .type_row()
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .when(!is_on, |name| name.text_color(muted))
                    .child(name.clone()),
            )
            .child(div().type_meta().text_color(muted).child(sentence.clone()))
            .child(
                div()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .child(last.clone()),
            );
        h_flex()
            .id(("rule", id.0))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(format!("{name}, {sentence}, {last}"))
            .aria_selected(is_selected)
            .w_full()
            .relative()
            .px_3()
            .py_3()
            .gap_4()
            .rounded(rems(0.75))
            .cursor_pointer()
            .map(|row| {
                if is_selected {
                    row.bg(theme.list_active).aria_active_descendant()
                } else {
                    row.hover(|style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = Some(id);
                this.focus.focus(window, cx);
                cx.emit(RulesEvent::Open {
                    rule: id,
                    focus: false,
                });
                cx.notify();
            }))
            .child(words)
            .child(
                div()
                    .id(("rule-switch-place", id.0))
                    .flex_none()
                    // The row must not open when someone switches it.
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        Switch::new(("rule-switch", id.0))
                            .checked(is_on)
                            .disabled(!can_change)
                            .accessibility_label(label)
                            .on_change(cx.listener(move |_, is_on: &bool, _, cx| {
                                cx.emit(RulesEvent::Switch(id, *is_on));
                            })),
                    ),
            )
            .children(is_start.then(|| StartRing::new(&self.focus, rems(0.75))))
            .children(is_selected.then(|| keep_in_sight(&self.scroll, &self.wants_sight)))
            .child(self.marks.note(id.0, &self.scroll))
            .into_any_element()
    }

    fn render_recipes(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        if !data.may(Permission::MakeRules) {
            return None;
        }
        let recipes = Recipe::ALL.into_iter();
        let recipes: Vec<_> = recipes
            .filter_map(|recipe| {
                let plan = recipe.plan(self.place, data)?;
                Some((recipe, rule_sentence(&plan, data)))
            })
            .collect();
        if recipes.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (muted, ring, hover) = (theme.muted_foreground, theme.ring, theme.list_hover);
        let border = theme.border;
        let tint = robot_tint(cx);
        let cards = recipes.into_iter().map(|(recipe, sentence)| {
            let name = recipe.name();
            h_flex()
                .id(recipe.id())
                .test_support()
                .role(Role::Button)
                .aria_label(format!("{name}. {sentence}"))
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
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(RulesEvent::Start(recipe))))
                .child(IconTile::new(Icon::new(recipe.icon()), tint, 2.25))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(div().type_row().font_weight(FontWeight::MEDIUM).child(name))
                        .child(div().type_meta().text_color(muted).child(sentence)),
                )
        });
        Some(
            v_flex()
                .px_3()
                .gap_3()
                .child(
                    div()
                        .type_row()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text("rule.recipes")),
                )
                .child(h_flex().items_stretch().flex_wrap().gap_3().children(cards))
                .into_any_element(),
        )
    }
}

impl Render for RulesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let groups = self.groups.clone();
        let groups: Vec<_> = groups
            .iter()
            .map(|(home, ids)| self.render_group(*home, ids, cx))
            .collect();
        let muted = cx.theme().muted_foreground;
        let nothing = groups.is_empty().then(|| {
            v_flex()
                .px_3()
                .pt_2()
                .gap_1()
                .child(div().type_heading().child(text("rule.empty")))
                .child(
                    div()
                        .type_message()
                        .text_color(muted)
                        .child(text("rule.empty_hint")),
                )
        });
        let recipes = self.render_recipes(cx);
        v_flex().size_full().child(self.render_header(cx)).child(
            div()
                .id("rule-list")
                .key_context(RULES_CONTEXT)
                .track_focus(&self.focus)
                .role(Role::ListBox)
                .aria_label(text("rule.page"))
                .relative()
                .flex_1()
                .min_h_0()
                .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
                .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
                .on_action(cx.listener(|this, _: &OpenEntry, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, |rule| RulesEvent::Open { rule, focus: true });
                }))
                .on_action(cx.listener(|this, _: &PeekEntry, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, RulesEvent::Peek);
                }))
                .on_action(cx.listener(|this, _: &EditEntry, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, RulesEvent::Edit);
                }))
                .on_action(cx.listener(|this, _: &DeleteEntry, window, cx| {
                    this.tell(window, cx, RulesEvent::Delete);
                }))
                .on_action(cx.listener(|_, _: &NewEntry, _, cx| cx.emit(RulesEvent::New)))
                .child(
                    div()
                        .id("rule-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(
                            v_flex()
                                .px_3()
                                .pb_8()
                                .gap_6()
                                .children(nothing)
                                .children(groups)
                                .children(recipes),
                        ),
                )
                .vertical_scrollbar(&self.scroll),
        )
    }
}
