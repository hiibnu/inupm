use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, ElementId, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::Button,
        h_flex,
        kbd::Kbd,
        menu::{ContextMenuExt, DropdownMenu, PopupMenu},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_ui::{Elevation, TypeScale, app_tokens, text, text_count, text_with};

use crate::shell::DraggedRow;

pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// Fills the menu of a row each time it opens.
pub type RowMenu = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// What a row adds quietly at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aside {
    /// The conversation has an unsent message.
    Draft,
    /// How many unsent messages there are in all.
    Drafts(usize),
    /// How many requests wait for an answer.
    Waiting(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Standing {
    Elsewhere,
    /// On screen beside the page that is selected.
    Open,
    Selected,
}

/// A destination in the sidebar.
#[derive(IntoElement)]
pub struct NavRow {
    id: ElementId,
    label: SharedString,
    /// More for the accessible name, such as someone's availability.
    detail: Option<SharedString>,
    leading: AnyElement,
    standing: Standing,
    unread: bool,
    muted: bool,
    mentions: usize,
    aside: Option<Aside>,
    menu: Option<RowMenu>,
    drag: Option<DraggedRow>,
    on_click: ClickHandler,
}

impl NavRow {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        leading: impl IntoElement,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            leading: leading.into_any_element(),
            standing: Standing::Elsewhere,
            unread: false,
            muted: false,
            mentions: 0,
            aside: None,
            menu: None,
            drag: None,
            on_click: Box::new(on_click),
        }
    }

    /// What moves when someone drags the row.
    pub fn drag(mut self, drag: Option<DraggedRow>) -> Self {
        self.drag = drag;
        self
    }

    /// Marks what is on screen even if it is not selected.
    pub fn open(mut self, is_open: bool) -> Self {
        if is_open && self.standing != Standing::Selected {
            self.standing = Standing::Open;
        }
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        if selected {
            self.standing = Standing::Selected;
        }
        self
    }

    pub fn detail(mut self, detail: Option<SharedString>) -> Self {
        self.detail = detail;
        self
    }

    /// Marks a conversation that only reports mentions.
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    pub fn aside(mut self, aside: Option<Aside>) -> Self {
        self.aside = aside;
        self
    }

    /// Opens with the right mouse button, and from a button that appears under
    /// the pointer.
    pub fn menu(mut self, menu: Option<RowMenu>) -> Self {
        self.menu = menu;
        self
    }

    pub fn unread(mut self, unread: bool, mentions: usize) -> Self {
        self.unread = unread;
        self.mentions = mentions;
        self
    }
}

impl NavRow {
    /// What the end of the row says: muted, mentioned, or unread.
    fn marks(&self, group: &SharedString, cx: &App) -> Option<impl IntoElement + use<>> {
        let theme = cx.theme();
        let is_dot = self.unread && self.mentions == 0;
        let marks = h_flex()
            .flex_none()
            .gap_2()
            // The button takes their place.
            .when(self.menu.is_some(), |marks| {
                marks.group_hover(group.clone(), Styled::invisible)
            })
            // Quiet, because nothing new happened.
            .children(self.aside.map(|aside| {
                let mark = div()
                    .type_meta()
                    .tabular()
                    .text_color(theme.muted_foreground);
                match aside {
                    Aside::Draft => mark.child(Icon::new(AppIcon::Pencil).small()),
                    Aside::Drafts(count) | Aside::Waiting(count) => {
                        mark.pr_1().child(count.to_string())
                    }
                }
            }))
            .when(self.muted, |marks| {
                marks.child(
                    Icon::new(AppIcon::BellOff)
                        .small()
                        .text_color(theme.muted_foreground),
                )
            })
            .when(self.mentions > 0, |marks| {
                marks.child(count_badge(self.mentions, cx))
            })
            .when(is_dot, |marks| {
                marks.child(
                    div()
                        .flex_none()
                        .size_2()
                        .mr_1()
                        .rounded_full()
                        .bg(theme.link),
                )
            });
        let has_news = is_dot || self.mentions > 0;
        (self.muted || self.aside.is_some() || has_news).then_some(marks)
    }
}

impl NavRow {
    /// What is unread, in words.
    fn news(&self) -> Option<SharedString> {
        if self.mentions > 0 {
            let count = self.mentions.to_string();
            Some(text_with("nav.mentions", "count", &count))
        } else {
            self.unread.then(|| text("nav.unread"))
        }
    }
}

impl RenderOnce for NavRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = SharedString::from(format!("{}-hovered", self.id));
        let is_hovered = window.use_keyed_state(key, cx, |_, _| false);
        let theme = cx.theme();
        let is_selected = self.standing == Standing::Selected;
        let is_quiet = self.standing == Standing::Elsewhere && !self.unread;
        let weight = if is_selected || self.unread {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        };
        let news = self.news();
        let muted = self.muted.then(|| text("settings.muted"));
        let aside = self.aside.map(|aside| match aside {
            Aside::Draft => text("drafts.one"),
            Aside::Drafts(count) => text_count("drafts.one", "drafts.count", count as u64),
            Aside::Waiting(count) => {
                text_count("approval.one_waiting", "approval.waiting", count as u64)
            }
        });
        let group = SharedString::from(format!("nav-{}", self.id));
        let marks = self.marks(&group, cx);
        let name = [Some(self.label.clone()), self.detail, muted, aside, news]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ");
        let more = self
            .menu
            .clone()
            .map(|menu| more_button(&group, &self.label, menu, cx));
        // Under the pointer the name ends before the button.
        let room = match (&self.menu, marks.is_some()) {
            (Some(_), has_marks) if *is_hovered.read(cx) => {
                rems(if has_marks { 0.75 } else { 2.125 })
            }
            _ => rems(0.),
        };
        let row = h_flex()
            .id(self.id)
            .group(group)
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(name)
            .aria_selected(is_selected)
            .focusable()
            .tab_index(0)
            .flex_none()
            .h(rems(2.625))
            .px_2()
            .gap(rems(0.6875))
            .rounded(rems(0.75))
            .border_1()
            .border_color(theme.transparent)
            .focus_visible(|style| style.border_color(theme.ring))
            .map(|row| match self.standing {
                Standing::Selected => row.bg(theme.sidebar_accent).raised(cx),
                Standing::Open => row.bg(theme.sidebar_accent.opacity(0.5)),
                Standing::Elsewhere => {
                    row.hover(|style| style.bg(theme.sidebar_accent.opacity(0.5)))
                }
            })
            .on_click(self.on_click)
            .when_some(self.drag, |row, drag| {
                row.on_drag(drag, |drag, _, _, cx| {
                    let drag = drag.clone();
                    cx.new(|_| drag)
                })
            })
            .child(self.leading)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pr(room)
                    .type_row()
                    .font_weight(weight)
                    .when(is_quiet, |label| label.text_color(theme.muted_foreground))
                    .truncate()
                    .child(self.label),
            )
            .children(marks)
            .children(more);
        match self.menu {
            Some(menu) => row
                .on_hover(move |is_over, _, cx| {
                    is_hovered.update(cx, |is_hovered, cx| {
                        *is_hovered = *is_over;
                        cx.notify();
                    });
                })
                // The menu gives the keyboard back to whoever has it now, which
                // must not become this row.
                .on_mouse_down(MouseButton::Right, |_, window, _| window.prevent_default())
                .context_menu(move |items, window, cx| menu(items, window, cx))
                .into_any_element(),
            None => row.into_any_element(),
        }
    }
}

/// Lies over the end of its row until it is needed. The keyboard opens the same
/// menu from the row itself, so this is no stop of its own.
fn more_button(
    group: &SharedString,
    label: &SharedString,
    menu: RowMenu,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let title = text_with("sidebar.menu_of", "name", label);
    div()
        .id(SharedString::from(format!("{group}-more")))
        .absolute()
        .right_2()
        // Otherwise a press would also open what the row stands for.
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .opacity(0.)
        .in_focus(|style| style.opacity(1.))
        .group_hover(group.clone(), |style| style.opacity(1.))
        .child(
            Button::new(SharedString::from(format!("{group}-menu")))
                .outline()
                .size(rems(1.75))
                .bg(theme.popover)
                .border_color(theme.border)
                .icon(IconName::Ellipsis)
                .tab_stop(false)
                .accessibility_label(title)
                .dropdown_menu(move |items, window, cx| menu(items, window, cx)),
        )
}

fn count_badge(count: usize, cx: &App) -> impl IntoElement {
    let tint = app_tokens(cx).badge;
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(rems(1.25))
        .min_w(rems(1.25))
        .px(rems(0.375))
        .rounded_full()
        .bg(tint.fill)
        .text_color(tint.ink)
        .type_micro()
        .font_weight(FontWeight::BOLD)
        .tabular()
        .child(count.to_string())
}

/// Looks like a field, and opens the quick switcher.
pub fn search(
    shortcut: Option<Kbd>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let label = text("switcher.open");
    h_flex()
        .id("search")
        .test_support()
        .role(Role::Button)
        .aria_label(label.clone())
        .focusable()
        .tab_index(0)
        .flex_1()
        .min_w_0()
        .h(rems(2.375))
        .px_3()
        .gap_2()
        .rounded(rems(0.75))
        .border_1()
        .border_color(theme.transparent)
        .bg(theme.tab_bar_segmented)
        .text_color(theme.muted_foreground)
        .hover(|style| style.text_color(theme.foreground))
        .focus_visible(|style| style.border_color(theme.ring))
        // Clicking it must not take the keyboard from the message being written.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
        .child(Icon::new(IconName::Search).small())
        .child(div().flex_1().min_w_0().truncate().type_row().child(label))
        .children(shortcut.map(|shortcut| shortcut.appearance(false)))
}

/// Something unread behind a destination. Red is only for mentions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Mention,
    Other,
}

/// A top-level destination in the rail: an icon in a tile with its name below.
#[derive(IntoElement)]
pub struct RailItem {
    id: ElementId,
    label: SharedString,
    icon: AppIcon,
    selected: bool,
    news: Option<Dot>,
    on_click: ClickHandler,
}

impl RailItem {
    pub fn new(
        id: impl Into<ElementId>,
        label: SharedString,
        icon: AppIcon,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label,
            icon,
            selected: false,
            news: None,
            on_click: Box::new(on_click),
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn news(mut self, news: Option<Dot>) -> Self {
        self.news = news;
        self
    }
}

impl RenderOnce for RailItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let group = SharedString::from(format!("rail-{}", self.label));
        let ink = if self.selected {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        v_flex()
            .id(self.id)
            .test_support()
            .group(group.clone())
            .role(Role::Button)
            .aria_label(if self.news.is_some() {
                format!("{}, {}", self.label, text("nav.unread")).into()
            } else {
                self.label.clone()
            })
            .aria_selected(self.selected)
            .focusable()
            .tab_index(0)
            .items_center()
            .p(rems(0.25))
            .rounded(rems(1.))
            .border_1()
            .border_color(theme.transparent)
            .focus_visible(|style| style.border_color(theme.ring))
            .gap(rems(0.3125))
            .text_color(ink)
            .on_click(self.on_click)
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(rems(3.25))
                    .h(rems(2.375))
                    .rounded(rems(0.875))
                    .map(|tile| {
                        if self.selected {
                            tile.bg(theme.sidebar_accent).raised(cx)
                        } else {
                            tile.group_hover(group, |style| {
                                style.bg(theme.sidebar_accent.opacity(0.5))
                            })
                        }
                    })
                    .child(Icon::new(self.icon).with_size(px(21.)))
                    .when_some(self.news, |tile, news| {
                        tile.child(
                            div()
                                .absolute()
                                .top_1p5()
                                .right_1p5()
                                .size(rems(0.5625))
                                .rounded_full()
                                .bg(match news {
                                    Dot::Mention => app_tokens(cx).badge.fill,
                                    Dot::Other => theme.link,
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .type_micro()
                    .when(self.selected, |label| {
                        label.font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(self.label),
            )
    }
}
