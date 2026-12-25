//! The menus of the sidebar and the sections someone makes there.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, SharedString, Styled, Window,
    component::{
        IconName, WindowExt,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{ConversationId, Permission, RowOrder, SectionId, Shelf};
use inupm_ui::{attention_menu, notice, text, text_with, undo_button};

use super::{Shell, conversations::Form, windows::Subject};
use crate::{NewChat, nav::RowMenu, section_form::SectionForm};

/// Identifies the notification about a deleted section.
struct SectionDeleted;

impl Shell {
    // Menus

    /// What can be done with one conversation.
    pub(super) fn row_menu(id: ConversationId, cx: &Context<Self>) -> RowMenu {
        let shell = cx.entity();
        Rc::new(move |menu, window, cx| {
            let this = shell.read(cx);
            let data = this.workspace.read(cx);
            let Some(chat) = data.conversation(id) else {
                return menu;
            };
            let is_starred = chat.mine.is_starred;
            let (is_unread, mentions) = this.news(chat, cx);
            // A muted conversation shows no mark but can still be read.
            let is_unread = is_unread || mentions > 0 || chat.is_unread() && !this.is_on_screen(id);
            let can_mark = is_unread || data.can_mark_unread(chat);
            let label = |on: bool, yes, no| text(if on { yes } else { no });
            let (move_to, hearing) = (shell.clone(), shell.clone());
            // The menu can cover the row it belongs to.
            menu.label(shortened(&chat.title()))
                .item(entry(
                    &shell,
                    label(is_starred, "sidebar.unstar", "sidebar.star"),
                    move |this, _, cx| this.mark(cx, |data| data.set_starred(id, !is_starred)),
                ))
                .item(
                    entry(
                        &shell,
                        label(is_unread, "inbox.mark_read", "inbox.mark_unread"),
                        move |this, _, cx| {
                            this.mark(cx, |data| {
                                if is_unread {
                                    data.mark_read(id);
                                    return true;
                                }
                                data.mark_unread(id)
                            });
                        },
                    )
                    .disabled(!can_mark),
                )
                .submenu(text("notify.title"), window, cx, move |menu, _, cx| {
                    let data = hearing.read(cx).workspace.read(cx);
                    let Some(chat) = data.conversation(id) else {
                        return menu;
                    };
                    let shell = hearing.clone();
                    attention_menu(menu, chat, data.now(), move |to, _, cx| {
                        shell.update(cx, |this, cx| this.mark(cx, |data| to.apply(id, data)));
                    })
                })
                .separator()
                .submenu(text("sidebar.move"), window, cx, move |menu, _, cx| {
                    Self::fill_move_menu(menu, id, &move_to, cx)
                })
                .separator()
                .item(entry(
                    &shell,
                    text("window.beside"),
                    move |this, window, cx| this.open_beside(id, window, cx),
                ))
                .item(entry(
                    &shell,
                    text("window.new"),
                    move |this, window, cx| {
                        this.open_apart(Subject::Conversation(id), window, cx);
                    },
                ))
        })
    }

    /// Every group a conversation can stand in, and a way to make another.
    fn fill_move_menu(
        menu: PopupMenu,
        id: ConversationId,
        shell: &Entity<Self>,
        cx: &App,
    ) -> PopupMenu {
        let data = shell.read(cx).workspace.read(cx);
        let Some(chat) = data.conversation(id) else {
            return menu;
        };
        let home = text(if chat.is_channel() {
            "nav.channels"
        } else {
            "nav.direct"
        });
        let current = data.shelf(chat);
        let goal = |section: Option<SectionId>, name: SharedString| {
            let is_here = match section {
                Some(section) => current == Shelf::Section(section),
                None => matches!(current, Shelf::Channels | Shelf::Chats),
            };
            entry(shell, name, move |this, _, cx| {
                this.mark(cx, |data| data.move_to_section(id, section));
            })
            .checked(is_here)
        };
        let menu = data.sections().iter().fold(menu, |menu, section| {
            menu.item(goal(Some(section.id), (&section.name).into()))
        });
        menu.item(goal(None, home))
            .separator()
            .item(entry(
                shell,
                text("sidebar.new_section"),
                move |this, window, cx| this.open_new_section(Some(id), window, cx),
            ))
            .scrollable(true)
    }

    pub(super) fn section_menu(id: SectionId, name: &str, cx: &Context<Self>) -> AnyElement {
        let entries = Self::section_entries(id, cx);
        let label = text_with("sidebar.menu_of", "name", name);
        Button::new(("section-menu", id.0))
            .ghost()
            .size(rems(1.5))
            .icon(IconName::Ellipsis)
            .accessibility_label(label.clone())
            .tooltip(label)
            .dropdown_menu(move |menu, window, cx| entries(menu, window, cx))
            .into_any_element()
    }

    /// What can be done with a section someone made.
    pub(super) fn section_entries(id: SectionId, cx: &Context<Self>) -> RowMenu {
        let shell = cx.entity();
        Rc::new(move |menu, _, cx| {
            let sections = shell.read(cx).workspace.read(cx).sections();
            let is_first = sections.first().is_some_and(|section| section.id == id);
            let is_last = sections.last().is_some_and(|section| section.id == id);
            let shift = |label, down| {
                entry(&shell, text(label), move |this, _, cx| {
                    this.mark(cx, |data| data.shift_section(id, down));
                })
            };
            let menu = menu
                .item(entry(
                    &shell,
                    text("sidebar.rename"),
                    move |this, window, cx| this.open_rename_section(id, window, cx),
                ))
                .item(shift("sidebar.up", false).disabled(is_first))
                .item(shift("sidebar.down", true).disabled(is_last))
                .separator();
            fill_orders(menu, &shell, Shelf::Section(id), cx)
                .separator()
                .item(entry(
                    &shell,
                    text("sidebar.delete"),
                    move |this, window, cx| this.delete_section(id, window, cx),
                ))
        })
    }

    /// How the rows of a part are sorted.
    pub(super) fn order_menu(group: Shelf, cx: &Context<Self>) -> RowMenu {
        let shell = cx.entity();
        Rc::new(move |menu, _, cx| fill_orders(menu, &shell, group, cx))
    }

    pub(super) fn channels_menu(cx: &Context<Self>) -> AnyElement {
        let shell = cx.entity();
        add_button("channels-menu", "sidebar.add")
            .dropdown_menu(move |menu, _, cx| {
                let data = shell.read(cx).workspace.read(cx);
                let menu = menu.when(data.may(Permission::CreateChannels), |menu| {
                    menu.item(entry(&shell, text("channel.create"), |this, window, cx| {
                        this.open_new_channel(SharedString::default(), window, cx);
                    }))
                });
                let menu = menu.when(data.may(Permission::SeeOpenPlaces), |menu| {
                    menu.item(entry(&shell, text("channel.browse"), Self::open_channels))
                        .separator()
                });
                menu.item(entry(
                    &shell,
                    text("sidebar.new_section"),
                    |this, window, cx| this.open_new_section(None, window, cx),
                ))
            })
            .into_any_element()
    }

    pub(super) fn new_chat_button(cx: &Context<Self>) -> AnyElement {
        add_button("new-chat", "channel.new_chat")
            .tooltip_with_action(text("channel.new_chat"), &NewChat, Some("Shell"))
            .on_click(cx.listener(|this, _, window, cx| this.open_new_chat(window, cx)))
            .into_any_element()
    }

    // Sections

    /// Asks for the name of a new section, for one conversation or still empty.
    fn open_new_section(
        &mut self,
        chat: Option<ConversationId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = ("sidebar.new_title", "sidebar.create");
        self.ask_section_name(None, words, window, cx, move |this, name, cx| {
            this.mark(cx, |data| {
                // The form accepts only names that are free.
                let Ok(section) = data.create_section(name) else {
                    return false;
                };
                if let Some(chat) = chat {
                    data.move_to_section(chat, Some(section));
                }
                true
            });
        });
    }

    fn open_rename_section(&mut self, id: SectionId, window: &mut Window, cx: &mut Context<Self>) {
        let words = ("sidebar.rename_title", "sidebar.save");
        self.ask_section_name(Some(id), words, window, cx, move |this, name, cx| {
            this.mark(cx, |data| data.rename_section(id, name));
        });
    }

    fn ask_section_name(
        &mut self,
        renamed: Option<SectionId>,
        (title, confirm): (&str, &'static str),
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &str, &mut Context<Self>) + 'static,
    ) {
        let form = cx.new(|cx| SectionForm::new(self.workspace.clone(), renamed, window, cx));
        let (field, shell) = (form.clone(), cx.weak_entity());
        Form {
            title: text(title),
            confirm,
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let Some(name) = form.update(cx, |form, cx| form.name(window, cx)) else {
                    return false;
                };
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| then(shell, &name, cx));
                true
            }),
        }
        .open(window, cx);
    }

    fn delete_section(&mut self, id: SectionId, window: &mut Window, cx: &mut Context<Self>) {
        let deleted = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.delete_section(id)
        });
        let Some(deleted) = deleted else {
            return;
        };
        let shell = cx.weak_entity();
        let undo = notice(|| text("sidebar.deleted"))
            .id1::<SectionDeleted>(("section", id.0))
            .action(undo_button("undo-delete-section", move |_, cx| {
                let deleted = deleted.clone();
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.mark(cx, |data| {
                        data.restore_section(deleted);
                        true
                    });
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}

fn fill_orders(menu: PopupMenu, shell: &Entity<Shell>, group: Shelf, cx: &App) -> PopupMenu {
    let current = shell.read(cx).workspace.read(cx).row_order(group);
    RowOrder::ALL.into_iter().fold(menu, |menu, order| {
        let label = match order {
            RowOrder::Manual => "sidebar.by_hand",
            RowOrder::Recent => "sidebar.by_time",
            RowOrder::Name => "sidebar.by_name",
        };
        menu.item(
            entry(shell, text(label), move |this, _, cx| {
                this.mark(cx, |data| data.set_row_order(group, order));
            })
            .checked(order == current),
        )
    })
}

/// A menu entry that acts once the menu has given the keyboard back.
pub(super) fn entry(
    shell: &Entity<Shell>,
    label: SharedString,
    then: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> PopupMenuItem {
    let (shell, then) = (shell.clone(), Rc::new(then));
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let then = then.clone();
        shell.update(cx, |_, cx| {
            cx.defer_in(window, move |_, window, cx| {
                cx.defer_in(window, move |this, window, cx| then(this, window, cx));
            });
        });
    })
}

pub(super) fn add_button(id: &'static str, label: &str) -> Button {
    Button::new(id)
        .ghost()
        .size(rems(1.5))
        .icon(IconName::Plus)
        .accessibility_label(text(label))
        .tooltip(text(label))
}

/// A group is named after everyone in it, and the title of a menu does not wrap.
pub(super) fn shortened(name: &str) -> String {
    const LONGEST: usize = 32;
    match name.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", name[..end].trim_end_matches([' ', ','])),
        None => name.to_owned(),
    }
}
