//! The dialog that asks which screen or window to share, where the system has no
//! picker of its own.

use std::cell::Cell;

use gpui_kit::{
    App, AppContext, Context, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Task, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IndexPath, Sizable, WindowExt,
        dialog::DialogId,
        h_flex,
        list::{List, ListDelegate, ListItem, ListState},
    },
    div, rems,
};
use inupm_media::SourceKind;
use inupm_ui::{RoomyDialog, TypeScale, text, text_with};

/// What can be shared: its kind, its title, and what stands for it.
pub type Found<T> = Vec<(SourceKind, String, T)>;

type Pick<T> = Box<dyn FnOnce(T, &mut Window, &mut App)>;

struct Sources<T> {
    /// The screens and the windows with their names, once the system told them.
    groups: Option<[Vec<(SharedString, T)>; 2]>,
    /// None at first: a second Enter on the button must not share a screen.
    active: Option<IndexPath>,
    /// Until the person chose.
    pick: Option<Pick<T>>,
    _looking: Task<()>,
}

/// Opens the dialog at once and fills it with what `looking` finds. Picking a row
/// is the whole answer.
pub fn ask_source<T: Clone + 'static>(
    looking: impl Future<Output = Found<T>> + 'static,
    pick: impl FnOnce(T, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> DialogId {
    let list = cx.new(|cx| {
        let looking = cx.spawn(async move |list, cx| {
            let groups = named(looking.await);
            // An error means that the dialog closed.
            _ = list.update(cx, |list: &mut ListState<Sources<T>>, cx| {
                list.delegate_mut().groups = Some(groups);
                cx.notify();
            });
        });
        let sources = Sources {
            groups: None,
            active: None,
            pick: Some(Box::new(pick)),
            _looking: looking,
        };
        ListState::new(sources, window, cx)
    });
    let is_new = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if is_new.replace(false) {
            list.update(cx, |list, cx| list.focus(window, cx));
        }
        dialog
            .w(window.rem_size() * 33.)
            // Enter without an active row is no answer.
            .on_ok(|_, _, _| false)
            .roomy(text("call.share"), List::new(&list).max_h(rems(22.75)))
    })
}

/// Windows gives its screens no names, and a program can leave out that of a window.
fn named<T>(found: Found<T>) -> [Vec<(SharedString, T)>; 2] {
    let mut groups = [Vec::new(), Vec::new()];
    for (kind, title, source) in found {
        let (group, unnamed) = match kind {
            SourceKind::Screen => (&mut groups[0], "call.screen_number"),
            SourceKind::Window => (&mut groups[1], "call.window_number"),
        };
        // A title can hold a line break, and every row has one line.
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let name = if title.is_empty() {
            text_with(unnamed, "number", &(group.len() + 1).to_string())
        } else {
            title.into()
        };
        group.push((name, source));
    }
    groups
}

impl<T> Sources<T> {
    fn get(&self, ix: IndexPath) -> Option<&(SharedString, T)> {
        self.groups.as_ref()?.get(ix.section)?.get(ix.row)
    }
}

/// In place of the rows.
fn said(words: &'static str, cx: &App) -> impl IntoElement + use<> {
    let words = text(words);
    div()
        .id("no-sources")
        .test_support()
        .role(Role::Status)
        .aria_label(words.clone())
        .px_2()
        .py_3()
        .type_row()
        .text_color(cx.theme().muted_foreground)
        .child(words)
}

impl<T: Clone + 'static> ListDelegate for Sources<T> {
    type Item = ListItem;

    fn sections_count(&self, _: &App) -> usize {
        2
    }

    fn items_count(&self, section: usize, _: &App) -> usize {
        self.groups.as_ref().map_or(0, |it| it[section].len())
    }

    fn item_accessibility_label(&self, ix: IndexPath, _: &App) -> Option<SharedString> {
        self.get(ix).map(|it| it.0.clone())
    }

    fn render_section_header(
        &mut self,
        section: usize,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        let heading = ["call.screens", "call.windows"][section];
        Some(
            h_flex()
                .h(rems(2.25))
                .px_2()
                .type_meta()
                .text_color(cx.theme().muted_foreground)
                .child(text(heading)),
        )
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let (name, _) = self.get(ix)?;
        let (id, icon) = [
            ("share-screen", AppIcon::Monitor),
            ("share-window", AppIcon::AppWindow),
        ][ix.section];
        let icon = Icon::new(icon).small();
        Some(
            ListItem::new((id, ix.row))
                .h(rems(2.75))
                .px_2()
                .rounded(rems(0.75))
                .cursor_pointer()
                .child(
                    h_flex()
                        .gap_3()
                        .child(icon.text_color(cx.theme().muted_foreground))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                // The program stands at the end of a title.
                                .text_ellipsis_middle()
                                .type_row()
                                .child(name.clone()),
                        ),
                ),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        said("call.no_sources", cx)
    }

    fn loading(&self, _: &App) -> bool {
        self.groups.is_none()
    }

    fn render_loading(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        said("call.looking_for_sources", cx)
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.active = ix;
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let chosen = self.active.and_then(|ix| self.get(ix));
        let chosen = chosen.map(|it| it.1.clone());
        if let Some((source, pick)) = chosen.and_then(|it| Some((it, self.pick.take()?))) {
            window.close_dialog(cx);
            pick(source, window, cx);
        }
    }
}
