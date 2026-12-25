//! The views that people keep under a name, and the page that is not one yet.

use gpui_kit::{
    App, Context, IntoElement, ParentElement, SharedString, Styled, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{SavedView, ViewId, ViewSetup};
use inupm_ui::{TypeScale, text, text_with};

use super::{TasksView, Width, note_bounds};
use crate::{
    menus::Floating,
    name_form::{NameWords, ask_name},
    undo::offer_setup_undo,
};

impl TasksView {
    /// The saved view on screen, changed or not.
    fn shown_view<'a>(&self, cx: &'a App) -> Option<&'a SavedView> {
        self.workspace.read(cx).view(self.view?)
    }

    /// What the page looks like without the changes since it was opened.
    fn starting_point(&self, cx: &App) -> ViewSetup {
        let view = self.shown_view(cx);
        let setup = view.map_or_else(|| ViewSetup::first(self.scope), |view| view.setup.clone());
        ViewSetup {
            filter: setup.filter.living(self.workspace.read(cx)),
            ..setup
        }
    }

    /// Without a saved view, another layout is only another way to look at all
    /// tasks.
    fn is_changed(&self, cx: &App) -> bool {
        let mut start = self.starting_point(cx);
        if self.shown_view(cx).is_none() {
            start.layout = self.setup.layout;
        }
        !self.setup.is_like(&start)
    }

    /// Shows a saved view, or the page as it was at first. Words that someone
    /// searches for stay.
    pub fn show_view(&mut self, view: Option<ViewId>, cx: &mut Context<Self>) {
        self.view = view;
        let mut setup = self.starting_point(cx);
        setup.filter.query = std::mem::take(&mut self.setup.filter.query);
        self.setup = setup;
        self.arrange(cx);
        if let Some(id) = self.selected {
            self.reveal(id);
        }
    }

    /// The view on screen where its button has no room for a name, so the name
    /// of the project comes first.
    pub(super) fn view_below_title(&self, cx: &App) -> Option<SharedString> {
        let view = self.shown_view(cx).filter(|_| self.width < Width::Wide)?;
        Some((&view.name).into())
    }

    pub(super) fn render_views(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let name = self.shown_view(cx).map(|view| (&view.name).into());
        let name = name.unwrap_or_else(|| text("view.all"));
        let is_changed = self.is_changed(cx);
        let muted = cx.theme().muted_foreground;
        let spoken = if is_changed {
            text_with("view.changed_name", "name", &name)
        } else {
            name.clone()
        };
        let label = format!("{}: {spoken}", text("view.title"));
        let has_words = self.width >= Width::Wide;
        let view = cx.entity().downgrade();
        let button = Button::new("task-views")
            .ghost()
            .small()
            .h(rems(1.75))
            .accessibility_label(label.clone())
            .tooltip(label)
            .child(
                h_flex()
                    .gap_1p5()
                    .type_row()
                    .text_color(muted)
                    .child(Icon::new(AppIcon::Bookmark).small())
                    .when(has_words, |button| {
                        button.child(div().max_w(rems(12.)).truncate().child(name))
                    })
                    .when(is_changed && has_words, |button| {
                        button.child(format!("· {}", text("view.changed")))
                    })
                    // The same without room for the word.
                    .when(is_changed && !has_words, |button| {
                        button.child(div().size(rems(0.375)).rounded_full().bg(muted))
                    })
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .dropdown_menu(move |menu, _, cx| Self::view_choices(&view, menu, cx));
        h_flex()
            .relative()
            .flex_none()
            .child(note_bounds(&self.views_spot))
            .child(button)
    }

    /// Opens the views from the keyboard.
    pub(super) fn choose_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = self.views_spot.get() else {
            return;
        };
        let view = cx.weak_entity();
        // The menu asks this page what it offers, which waits for this update.
        cx.defer_in(window, move |this, window, cx| {
            let choices = this.choices(cx);
            let menu = PopupMenu::build(window, cx, |menu, _, _| fill(menu, choices, &view));
            let at = button.bottom_left() + point(px(0.), px(4.));
            let clear = |this: &mut Self| this.menu = None;
            let home = this.focus.clone();
            this.menu = Some(Floating::open(at, menu, window, cx, home, clear));
            cx.notify();
        });
    }

    fn view_choices(view: &WeakEntity<Self>, menu: PopupMenu, cx: &App) -> PopupMenu {
        // An error means the page closed.
        match view.read_with(cx, Self::choices) {
            Ok(choices) => fill(menu, choices, view),
            Err(_) => menu,
        }
    }

    fn choices(&self, cx: &App) -> ViewChoices {
        let data = self.workspace.read(cx);
        let views = data.views(self.scope);
        ViewChoices {
            views: views.map(|view| (view.id, (&view.name).into())).collect(),
            current: self.shown_view(cx).map(|view| view.id),
            is_changed: self.is_changed(cx),
        }
    }

    fn act_on_view(&mut self, act: ViewAct, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            ViewAct::Show(view) => self.show_view(view, cx),
            ViewAct::Revert => self.show_view(self.view, cx),
            ViewAct::Update => self.update_view(window, cx),
            ViewAct::SaveAs => Self::after_menu(window, cx, Self::ask_new_view),
            ViewAct::Rename => Self::after_menu(window, cx, Self::ask_view_name),
            ViewAct::Delete => self.delete_view(window, cx),
        }
    }

    /// A menu first gives the keyboard back, which a dialog then remembers.
    fn after_menu(
        window: &mut Window,
        cx: &mut Context<Self>,
        then: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        cx.defer_in(window, move |_, window, cx| {
            cx.defer_in(window, then);
        });
    }

    fn update_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, name)) = self.shown_view(cx).map(|view| (view.id, view.name.clone())) else {
            return;
        };
        let setup = self.setup.clone();
        let updated = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.update_view(id, &setup)
        });
        let words = text_with("view.updated", "name", &name);
        let changes = updated.into_iter().collect();
        offer_setup_undo(&self.workspace, words, changes, window, cx);
    }

    fn delete_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, name)) = self.shown_view(cx).map(|view| (view.id, view.name.clone())) else {
            return;
        };
        // The page stays as it is, and is the view again if this is undone.
        let deleted = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.delete_view(id)
        });
        let words = text_with("view.deleted", "name", &name);
        let changes = deleted.into_iter().collect();
        offer_setup_undo(&self.workspace, words, changes, window, cx);
    }

    fn ask_new_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, view) = (self.scope, cx.weak_entity());
        ask_name(
            &self.workspace,
            view_words("view.new_title", "view.save"),
            SharedString::default(),
            window,
            cx,
            move |data, typed| data.check_view_name(scope, typed, None),
            move |name, _, cx| {
                // An error means the page closed.
                _ = view.update(cx, |this, cx| {
                    let setup = this.setup.clone();
                    let saved = this.workspace.update(cx, |data, cx| {
                        cx.notify();
                        data.save_view(scope, name, &setup)
                    });
                    // The dialog accepts only names that are free.
                    if let Ok(id) = saved {
                        this.view = Some(id);
                        cx.notify();
                    }
                });
            },
        );
    }

    fn ask_view_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, name)) = self.shown_view(cx).map(|view| (view.id, view.name.clone())) else {
            return;
        };
        let (scope, workspace) = (self.scope, self.workspace.clone());
        ask_name(
            &self.workspace,
            view_words("view.rename_title", "view.rename_confirm"),
            name.into(),
            window,
            cx,
            move |data, typed| data.check_view_name(scope, typed, Some(id)),
            move |name, window, cx| {
                let renamed = workspace.update(cx, |data, cx| {
                    cx.notify();
                    data.rename_view(id, name)
                });
                // The dialog accepts only names that are free.
                let changes = renamed.ok().flatten().into_iter().collect();
                let words = text_with("view.renamed", "name", name);
                offer_setup_undo(&workspace, words, changes, window, cx);
            },
        );
    }
}

fn view_words(title: &str, confirm: &'static str) -> NameWords {
    NameWords {
        title: text(title),
        hint: Some(text("view.hint")),
        placeholder: "view.placeholder",
        confirm,
        taken: "view.taken",
        too_long: "view.too_long",
    }
}

/// What the menu of the views offers now.
struct ViewChoices {
    views: Vec<(ViewId, SharedString)>,
    current: Option<ViewId>,
    is_changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewAct {
    /// The page as it was at first, without a view.
    Show(Option<ViewId>),
    Update,
    Revert,
    SaveAs,
    Rename,
    Delete,
}

fn fill(menu: PopupMenu, choices: ViewChoices, view: &WeakEntity<TasksView>) -> PopupMenu {
    let item = |act: ViewAct, name: SharedString| {
        let view = view.clone();
        PopupMenuItem::new(name).on_click(move |_, window, cx| {
            // An error means the page closed.
            _ = view.update(cx, |view, cx| view.act_on_view(act, window, cx));
        })
    };
    let ViewChoices {
        views,
        current,
        is_changed,
    } = choices;
    let all = item(ViewAct::Show(None), text("view.all")).checked(current.is_none());
    let mut menu = menu.item(all);
    for (id, name) in views {
        let shown = item(ViewAct::Show(Some(id)), name).checked(current == Some(id));
        menu = menu.item(shown);
    }
    menu = menu.separator();
    if is_changed {
        if current.is_some() {
            menu = menu.item(item(ViewAct::Update, text("view.update")));
        }
        menu = menu.item(item(ViewAct::Revert, text("view.revert")));
    }
    menu = menu.item(item(ViewAct::SaveAs, text("view.save_as")));
    if current.is_some() {
        menu = menu
            .separator()
            .item(item(ViewAct::Rename, text("view.rename")))
            .item(item(ViewAct::Delete, text("view.delete")));
    }
    menu
}
