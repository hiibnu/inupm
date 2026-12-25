//! The panel to choose an emoji from. The keyboard stays in the search field:
//! arrows move through the grid and Enter picks.

mod gifs;

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, ScrollStrategy,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    UniformListScrollHandle, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems, uniform_list,
};
use inupm_domain::{Attachment, Emoji, EmojiGroup, NewFile, Workspace, known_emoji};
use inupm_ui::{EmojiGlyph, TypeScale, emoji_label, emoji_text, soft_input, text, text_with};

use crate::{CloseEmoji, EmojiAbove, EmojiBelow, NextEmoji, PickEmoji, PreviousEmoji};

/// Around the panel.
pub const EMOJI_CONTEXT: &str = "EmojiPanel";
const COLUMNS: usize = 9;
/// Side of one emoji in the grid, in rem.
const CELL: f32 = 2.25;
/// Rows on screen before the grid scrolls.
const SHOWN: f32 = 7.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmojiEvent {
    Picked(Emoji),
    /// A moving picture to send.
    Gif(NewFile),
    Closed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Emoji,
    Gif,
}

enum Row {
    Title(&'static str),
    /// Positions in the list of emoji.
    Emoji(Range<usize>),
}

/// A part of the grid that a button leads to.
struct Section {
    title: &'static str,
    icon: AppIcon,
    /// The row with its title.
    row: usize,
    /// Its first emoji.
    first: usize,
}

/// Finds an emoji by name or by looking around. Lives as long as it is open.
pub struct EmojiPanel {
    workspace: Entity<Workspace>,
    field: Entity<InputState>,
    emoji: Vec<Emoji>,
    rows: Vec<Row>,
    sections: Vec<Section>,
    tab: Tab,
    /// The moving pictures that fit, and all of them to look at. Without any
    /// there is no tab for them.
    gifs: Vec<usize>,
    previews: Vec<Attachment>,
    gif_scroll: ScrollHandle,
    /// The chosen one of what the tab shows.
    chosen: usize,
    scroll: UniformListScrollHandle,
    _typing: Subscription,
}

impl EventEmitter<EmojiEvent> for EmojiPanel {}

impl Focusable for EmojiPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.read(cx).focus_handle(cx)
    }
}

fn group_look(group: EmojiGroup) -> (&'static str, AppIcon) {
    match group {
        EmojiGroup::Faces => ("emoji.faces", AppIcon::FaceSlightlySmiling),
        EmojiGroup::People => ("emoji.people", AppIcon::Hand),
        EmojiGroup::Nature => ("emoji.nature", AppIcon::Leaf),
        EmojiGroup::Food => ("emoji.food", AppIcon::Utensils),
        EmojiGroup::Places => ("emoji.places", AppIcon::Car),
        EmojiGroup::Events => ("emoji.events", AppIcon::PartyPopper),
        EmojiGroup::Work => ("emoji.work", AppIcon::Briefcase),
        EmojiGroup::Signs => ("emoji.signs", AppIcon::Shapes),
    }
}

impl EmojiPanel {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("emoji.search")));
        let typing = cx.subscribe(&field, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.fill(cx);
            }
        });
        let mut this = Self {
            workspace,
            field,
            emoji: Vec::new(),
            rows: Vec::new(),
            sections: Vec::new(),
            tab: Tab::default(),
            gifs: Vec::new(),
            previews: Vec::new(),
            gif_scroll: ScrollHandle::new(),
            chosen: 0,
            scroll: UniformListScrollHandle::new(),
            _typing: typing,
        };
        this.fill(cx);
        this
    }

    /// Lays out what fits the typed name, or everything.
    fn fill(&mut self, cx: &mut Context<Self>) {
        self.emoji.clear();
        self.rows.clear();
        self.sections.clear();
        self.chosen = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
        let typed = self.field.read(cx).value();
        self.gifs = gifs::found(&typed);
        let data = self.workspace.read(cx);
        if !typed.trim().is_empty() {
            let found = data.find_emoji(&typed);
            self.add(found);
            return;
        }
        let recent = data.recent_emoji().cloned().collect();
        let own = data.custom_emoji().into_iter();
        let own = own.map(|it| Emoji::Custom(it.id)).collect();
        self.add_section("emoji.recent", AppIcon::Clock, recent);
        self.add_section("emoji.custom", AppIcon::Star, own);
        for (group, known) in known_emoji() {
            let (title, icon) = group_look(group);
            let known = known.iter().map(|it| Emoji::Plain(it.glyph.into()));
            self.add_section(title, icon, known.collect());
        }
    }

    fn add_section(&mut self, title: &'static str, icon: AppIcon, emoji: Vec<Emoji>) {
        if emoji.is_empty() {
            return;
        }
        self.sections.push(Section {
            title,
            icon,
            row: self.rows.len(),
            first: self.emoji.len(),
        });
        self.rows.push(Row::Title(title));
        self.add(emoji);
    }

    fn add(&mut self, emoji: Vec<Emoji>) {
        let mut start = self.emoji.len();
        self.emoji.extend(emoji);
        while start < self.emoji.len() {
            let end = (start + COLUMNS).min(self.emoji.len());
            self.rows.push(Row::Emoji(start..end));
            start = end;
        }
    }

    fn show_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.chosen = 0;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.gif_scroll.scroll_to_item(0);
        }
        let find = match tab {
            Tab::Emoji => "emoji.search",
            Tab::Gif => "gif.search",
        };
        self.field.update(cx, |field, cx| {
            field.set_placeholder(text(find), window, cx);
            field.focus(window, cx);
        });
        cx.notify();
    }

    /// How many the tab shows.
    fn count(&self) -> usize {
        match self.tab {
            Tab::Emoji => self.emoji.len(),
            Tab::Gif => self.gifs.len(),
        }
    }

    pub fn chosen(&self) -> Option<&Emoji> {
        self.emoji.get(self.chosen)
    }

    fn choose(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.chosen != ix {
            self.chosen = ix;
            cx.notify();
        }
    }

    fn row_of(&self, ix: usize) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.position(|row| matches!(row, Row::Emoji(range) if range.contains(&ix)))
    }

    fn show(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.choose(ix, cx);
        if self.tab == Tab::Gif {
            self.gif_scroll.scroll_to_item(ix / gifs::COLUMNS);
            return;
        }
        if let Some(row) = self.row_of(ix) {
            // The first row keeps its title in view.
            let row = if row == 1 { 0 } else { row };
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
    }

    fn step(&mut self, is_forward: bool, cx: &mut Context<Self>) {
        let next = if is_forward {
            (self.chosen + 1).min(self.count().saturating_sub(1))
        } else {
            self.chosen.saturating_sub(1)
        };
        self.show(next, cx);
    }

    /// Goes one row up or down and stays in the column where there is one.
    fn step_row(&mut self, is_down: bool, cx: &mut Context<Self>) {
        if self.tab == Tab::Gif {
            let next = if is_down {
                self.chosen + gifs::COLUMNS
            } else {
                self.chosen.wrapping_sub(gifs::COLUMNS)
            };
            if next < self.gifs.len() {
                self.show(next, cx);
            }
            return;
        }
        let Some(at) = self.row_of(self.chosen) else {
            return;
        };
        let cells = |row: &Row| match row {
            Row::Emoji(range) => Some(range.clone()),
            Row::Title(_) => None,
        };
        let Some(own) = cells(&self.rows[at]) else {
            return;
        };
        let next = if is_down {
            self.rows[at + 1..].iter().find_map(cells)
        } else {
            self.rows[..at].iter().rev().find_map(cells)
        };
        if let Some(next) = next {
            self.show((next.start + self.chosen - own.start).min(next.end - 1), cx);
        }
    }

    fn pick(&mut self, cx: &mut Context<Self>) {
        if self.tab == Tab::Gif {
            self.pick_gif(cx);
            return;
        }
        let Some(emoji) = self.chosen().cloned() else {
            return;
        };
        self.workspace.update(cx, |workspace, cx| {
            workspace.note_emoji(emoji.clone());
            cx.notify();
        });
        cx.emit(EmojiEvent::Picked(emoji));
    }

    fn render_sections(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let row_now = self.row_of(self.chosen).unwrap_or(0);
        let now = self.sections.iter().rposition(|it| it.row <= row_now);
        let buttons = self.sections.iter().enumerate().map(|(ix, section)| {
            let (row, first) = (section.row, section.first);
            Button::new(("emoji-section", ix))
                .ghost()
                .small()
                .size(rems(2.))
                .icon(section.icon)
                .when(now != Some(ix), |button| {
                    button.text_color(cx.theme().muted_foreground)
                })
                .when(now == Some(ix), |button| button.bg(cx.theme().list_active))
                .accessibility_label(text(section.title))
                .tooltip(text(section.title))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose(first, cx);
                    this.scroll.scroll_to_item(row, ScrollStrategy::Top);
                    this.field.update(cx, |field, cx| field.focus(window, cx));
                }))
        });
        (!self.sections.is_empty()).then(|| h_flex().justify_between().children(buttons))
    }

    fn render_row(&self, ix: usize, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let range = match &self.rows[ix] {
            Row::Title(title) => {
                return div()
                    .h(rems(CELL))
                    .flex()
                    .items_end()
                    .px_1()
                    .pb_1()
                    .type_meta()
                    .text_color(theme.muted_foreground)
                    .child(text(title))
                    .into_any_element();
            }
            Row::Emoji(range) => range.clone(),
        };
        let data = self.workspace.read(cx);
        let count = self.emoji.len();
        let cells = range.map(|ix| {
            let emoji = &self.emoji[ix];
            let is_chosen = ix == self.chosen;
            div()
                .id(("emoji", ix))
                .test_support()
                .role(Role::ListBoxOption)
                .aria_label(emoji_label(emoji, data))
                .aria_selected(is_chosen)
                .aria_position_in_set(ix + 1)
                .aria_size_of_set(count)
                .flex()
                .items_center()
                .justify_center()
                .size(rems(CELL))
                .rounded(rems(0.625))
                .cursor_pointer()
                .when(is_chosen, |cell| cell.bg(theme.list_active))
                .child(EmojiGlyph::new(emoji, 1.375, data))
                .on_mouse_move(cx.listener(move |this, _, _, cx| this.choose(ix, cx)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose(ix, cx);
                    this.pick(cx);
                }))
        });
        h_flex().h(rems(CELL)).children(cells).into_any_element()
    }

    /// Names what Enter would pick.
    fn render_foot(&self, cx: &App) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let chosen = self.chosen().map(|emoji| {
            let name = match emoji {
                Emoji::Plain(_) => emoji_label(emoji, data),
                Emoji::Custom(_) => emoji_text(emoji, data).into(),
            };
            h_flex()
                .gap_2p5()
                .child(EmojiGlyph::new(emoji, 1.625, data))
                .child(div().type_row().truncate().child(name))
        });
        let line = h_flex()
            .flex_none()
            .h(rems(3.))
            .px_1()
            .pt_2()
            .border_t_1()
            .border_color(cx.theme().border);
        match chosen {
            Some(chosen) => line.child(chosen),
            None => line
                .type_meta()
                .text_color(cx.theme().muted_foreground)
                .child(text("emoji.nothing")),
        }
    }

    /// The keyboard stays in the field, so its name also tells what is chosen.
    fn field_label(&self, cx: &App) -> SharedString {
        if self.tab == Tab::Gif {
            return self.gif_label();
        }
        let data = self.workspace.read(cx);
        self.chosen().map_or_else(
            || text("emoji.nothing"),
            |emoji| text_with("emoji.chosen", "name", &emoji_label(emoji, data)),
        )
    }
}

impl EmojiPanel {
    fn render_emoji(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let grid = uniform_list(
            "emoji-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|ix| this.render_row(ix, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        div()
            .id("emoji-grid")
            .role(Role::ListBox)
            .aria_label(text("emoji.title"))
            .relative()
            .h(rems(CELL * SHOWN))
            .child(grid)
            .vertical_scrollbar(&self.scroll)
    }
}

impl Render for EmojiPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("emoji-panel")
            .test_support()
            .key_context(EMOJI_CONTEXT)
            .on_action(cx.listener(|this, _: &NextEmoji, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousEmoji, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &EmojiBelow, _, cx| this.step_row(true, cx)))
            .on_action(cx.listener(|this, _: &EmojiAbove, _, cx| this.step_row(false, cx)))
            .on_action(cx.listener(|this, _: &PickEmoji, _, cx| this.pick(cx)))
            .on_action(cx.listener(|_, _: &CloseEmoji, _, cx| cx.emit(EmojiEvent::Closed)))
            .w(rems(CELL * 9. + 0.75))
            .gap_2()
            .children(self.render_tabs(cx))
            .child(
                soft_input(&self.field, cx)
                    .aria_label(self.field_label(cx))
                    .prefix(
                        Icon::new(IconName::Search)
                            .small()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .map(|panel| match self.tab {
                Tab::Emoji => panel
                    .children(self.render_sections(cx))
                    .child(self.render_emoji(cx))
                    .child(self.render_foot(cx)),
                Tab::Gif => panel
                    .child(self.render_gifs(window, cx))
                    .child(self.render_gif_foot(cx)),
            })
    }
}
