//! What the sidebar lists.

use gpui_kit::{
    App, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        kbd::Kbd,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    Capability, Conversation, ConversationId, ConversationKind, Project, ProjectId, SectionId,
    Shelf,
};
use inupm_tasks::Scope;
use inupm_ui::{IconTile, PersonToken, TokenSize, TypeScale, app_tokens, conversation_tile, text};

use super::{
    Place, Shell,
    arrange::{DraggedSection, ROW_CONTEXT},
    windows::is_apart,
};
use crate::{
    RowDown, RowUp, ToggleSwitcher, ToggleUnreadOnly,
    heading::Heading,
    nav::{self, Aside, NavRow},
    reveal::Reveal,
};

/// A part of the sidebar with what it shows.
pub(super) struct Part<'a> {
    pub(super) group: Shelf,
    pub(super) chats: Vec<&'a Conversation>,
    /// How many conversations it leaves out.
    pub(super) hidden: usize,
}

impl Shell {
    // Contents

    /// The parts of the sidebar from top to bottom, with everything the
    /// current member is in and what is on screen. A chat nobody wrote in yet
    /// is not worth a row later on, unless it was given a place. A folded part
    /// still shows what is new in it.
    pub(super) fn shelves<'a>(&'a self, cx: &'a App) -> Vec<Part<'a>> {
        let data = self.workspace.read(cx);
        let own = data
            .sections()
            .iter()
            .map(|section| Shelf::Section(section.id));
        let shelves = std::iter::once(Shelf::Starred).chain(own);
        let shelves = shelves.chain([Shelf::Channels, Shelf::Projects, Shelf::Chats]);
        let mut parts: Vec<_> = shelves
            .map(|group| Part {
                group,
                chats: Vec::new(),
                hidden: 0,
            })
            .collect();
        for chat in data.visible_conversations() {
            let is_shown = self.is_on_screen(chat.id);
            let is_open = data.is_in(chat) && !chat.is_archived;
            let is_worth_it = || {
                chat.is_started()
                    || data.shelf(chat) != Shelf::Chats
                    || self.has_hidden_draft(chat.id, cx)
            };
            if !(is_shown || is_open && is_worth_it()) {
                continue;
            }
            let group = data.shelf(chat);
            let Some(part) = parts.iter_mut().find(|part| part.group == group) else {
                continue;
            };
            let has_news = || {
                let (is_unread, mentions) = self.news(chat, cx);
                is_unread || mentions > 0
            };
            if (data.is_unread_only() || data.is_folded(group)) && !is_shown && !has_news() {
                part.hidden += 1;
            } else {
                part.chats.push(chat);
            }
        }
        for part in &mut parts {
            data.sort_rows(part.group, &mut part.chats);
        }
        parts
    }

    /// What the sidebar lists, from top to bottom.
    pub(super) fn listed<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = &'a Conversation> + use<'a> {
        self.shelves(cx).into_iter().flat_map(|part| part.chats)
    }

    pub(super) fn is_on_screen(&self, id: ConversationId) -> bool {
        self.on_screen().any(|shown| shown == id)
    }

    /// Unread mentions, and whether anything unread is worth a mark. What is
    /// on screen no longer needs announcing, unless it was marked by hand.
    pub(super) fn news(&self, chat: &Conversation, cx: &App) -> (bool, usize) {
        let is_read = self.is_reading(chat.id, cx) || is_apart(chat.id, cx);
        if is_read && !chat.mine.is_kept_unread {
            return (false, 0);
        }
        let mentions = self.workspace.read(cx).unread_mentions(chat.id);
        (chat.has_news(), mentions)
    }

    // Rows

    pub(super) fn render_sidebar(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_there = |place| self.is_open_to_me(place, cx);
        let mut list = v_flex()
            .pt_2()
            .px_2()
            .pb_4()
            .gap(rems(0.1875))
            .children(
                is_there(Place::Threads).then(|| {
                    Reveal::new("threads-place", &self.sidebar_scroll, self.threads_row(cx))
                }),
            )
            .child(Reveal::new(
                "drafts-place",
                &self.sidebar_scroll,
                self.drafts_row(cx),
            ))
            .children(is_there(Place::Approvals).then(|| {
                Reveal::new(
                    "approvals-place",
                    &self.sidebar_scroll,
                    self.approvals_row(cx),
                )
            }))
            .children(is_there(Place::Attendance).then(|| {
                Reveal::new(
                    "attendance-place",
                    &self.sidebar_scroll,
                    self.attendance_row(cx),
                )
            }))
            .children(
                is_there(Place::Sales)
                    .then(|| Reveal::new("sales-place", &self.sidebar_scroll, self.sales_row(cx))),
            )
            .children(
                is_there(Place::Goals)
                    .then(|| Reveal::new("goals-place", &self.sidebar_scroll, self.goals_row(cx))),
            );
        let parts = self.shelves(cx);
        let is_filtered = self.is_filtered(cx);
        let is_all_read = is_filtered && parts.iter().all(|part| part.chats.is_empty());
        list = list.children(parts.iter().filter_map(|part| self.render_part(part, cx)));
        if is_all_read {
            list = list.child(quiet_line("sidebar.all_read", cx).pt_6());
        }
        let list = Self::follow_drags(list, cx);

        v_flex()
            .size_full()
            .child(self.render_workspace_name(cx))
            .child(
                h_flex()
                    .flex_none()
                    .mx_4()
                    .mt_4()
                    .gap_1()
                    .child(nav::search(
                        Kbd::binding_for_action(&ToggleSwitcher, Some("Shell"), window),
                        cx.listener(|this, _, window, cx| this.open_switcher(window, cx)),
                        cx,
                    ))
                    .child(
                        Button::new("unread-only")
                            .ghost()
                            .size(rems(2.375))
                            .icon(AppIcon::ListFilter)
                            .selected(is_filtered)
                            .accessibility_label(text("sidebar.unread_only"))
                            .tooltip_with_action(
                                text("sidebar.unread_only"),
                                &ToggleUnreadOnly,
                                Some("Shell"),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_unread_only(window, cx);
                            })),
                    ),
            )
            .children(is_filtered.then(|| Self::render_filter_line(cx)))
            .child(
                div()
                    .id("sidebar-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll)
                    .child(list),
            )
    }

    /// Says that rows are missing on purpose, and brings them back.
    fn render_filter_line(cx: &Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .flex_none()
            .pl_6()
            .pr_4()
            .pt_2()
            .gap_2()
            .justify_between()
            .type_meta()
            .text_color(cx.theme().muted_foreground)
            .child(text("sidebar.only_unread"))
            .child(
                Button::new("show-all-rows")
                    .ghost()
                    .small()
                    .label(text("sidebar.show_all"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_unread_only(window, cx);
                    })),
            )
    }

    /// One part of the sidebar with its heading, if it is worth showing.
    fn render_part(&self, part: &Part<'_>, cx: &Context<Self>) -> Option<Div> {
        let data = self.workspace.read(cx);
        let group = part.group;
        let is_filtered = data.is_unread_only();
        if part.chats.is_empty() && (is_filtered || group == Shelf::Starred && part.hidden == 0) {
            return None;
        }
        let can_chat = data.offers(Capability::DirectMessages);
        if part.chats.is_empty() && group == Shelf::Chats && !can_chat {
            return None;
        }
        let label = match group {
            Shelf::Starred => text("sidebar.starred"),
            Shelf::Section(id) => {
                let mut sections = data.sections().iter();
                (&sections.find(|section| section.id == id)?.name).into()
            }
            Shelf::Channels => text("nav.channels"),
            Shelf::Projects => text("nav.projects"),
            Shelf::Chats => text("nav.direct"),
        };
        let action = match group {
            Shelf::Channels => Some(Self::channels_menu(cx)),
            Shelf::Chats => can_chat.then(|| Self::new_chat_button(cx)),
            Shelf::Section(id) => Some(Self::section_menu(id, &label, cx)),
            Shelf::Projects => self.projects_buttons(cx),
            Shelf::Starred => None,
        };
        let is_folded = data.is_folded(group);
        let is_bare = data.is_on_server() && action.is_none();
        let projects = if group == Shelf::Projects {
            // An archived one stays while it is on screen.
            let mut projects = data.projects();
            let archived = data.archived_projects().into_iter();
            projects.extend(archived.filter(|it| self.is_project_here(it.id, cx)));
            projects
        } else {
            Vec::new()
        };
        let mut projects = projects;
        let count = projects.len();
        if group == Shelf::Projects && count == 0 && is_bare {
            // A guest sees none and makes none.
            return None;
        }
        if is_folded {
            projects.retain(|it| self.is_project_here(it.id, cx));
        }
        let hidden = part.hidden + count - projects.len();
        let heading = Heading::new(heading_id(group), label.clone())
            .hidden((is_folded && !is_filtered).then_some(hidden))
            .action(action)
            // The filter shows every part anyway.
            .when(!is_filtered, |heading| {
                heading.on_fold(cx.listener(move |this, _, _, cx| {
                    this.set_folded(group, !is_folded, cx);
                }))
            })
            .drag(match group {
                Shelf::Section(id) if !is_filtered => Some(DraggedSection { id, name: label }),
                _ => None,
            })
            .menu(match group {
                Shelf::Starred | Shelf::Channels | Shelf::Chats => {
                    Some(Self::order_menu(group, cx))
                }
                Shelf::Section(id) => Some(Self::section_entries(id, cx)),
                Shelf::Projects => None,
            });
        let heading = div()
            .key_context(ROW_CONTEXT)
            .when_some(section_of(group), |heading, id| {
                heading
                    .on_action(cx.listener(move |this, _: &RowUp, _, cx| {
                        this.mark(cx, |data| data.shift_section(id, false));
                    }))
                    .on_action(cx.listener(move |this, _: &RowDown, _, cx| {
                        this.mark(cx, |data| data.shift_section(id, true));
                    }))
            })
            .child(heading);
        let (key, number) = heading_id(group);
        let place = SharedString::from(format!("{key}-place"));
        let mut rows = v_flex().gap(rems(0.1875)).child(Reveal::new(
            ElementId::NamedInteger(place, number),
            &self.sidebar_scroll,
            heading,
        ));
        rows = rows.children(projects.into_iter().map(|it| {
            let id = ("project-place", it.id.0);
            Reveal::new(id, &self.sidebar_scroll, self.project_row(it, cx))
        }));
        let is_empty = part.chats.is_empty() && part.hidden == 0;
        if is_empty && matches!(group, Shelf::Section(_)) && !is_folded {
            rows = rows.child(quiet_line("sidebar.empty", cx));
        }
        let chats = part.chats.iter();
        let rows = rows.children(chats.map(|chat| self.conversation_place(chat, group, cx)));
        Some(self.take_drops(rows, group, cx))
    }

    fn threads_row(&self, cx: &Context<Self>) -> NavRow {
        let threads = self.workspace.read(cx).followed_threads();
        let has_news = threads.iter().any(|thread| thread.unread > 0);
        self.nav_row(
            "threads",
            text("thread.title"),
            IconTile::new(
                Icon::new(AppIcon::MessageCircle),
                app_tokens(cx).pastel(2),
                1.75,
            ),
            Place::Threads,
            cx,
        )
        .unread(has_news, 0)
    }

    /// Always there, so the rows below keep their places while someone writes.
    fn drafts_row(&self, cx: &Context<Self>) -> NavRow {
        let data = self.workspace.read(cx);
        let count = data.drafts().count() + data.all_scheduled().len();
        self.nav_row(
            "drafts",
            text("nav.drafts"),
            IconTile::new(Icon::new(AppIcon::Pencil), app_tokens(cx).pastel(4), 1.75),
            Place::Drafts,
            cx,
        )
        .aside((count > 0).then_some(Aside::Drafts(count)))
    }

    fn approvals_row(&self, cx: &Context<Self>) -> NavRow {
        let count = self.workspace.read(cx).approvals_for_me().len();
        self.nav_row(
            "approvals",
            text("approval.title"),
            IconTile::new(Icon::new(AppIcon::Stamp), app_tokens(cx).pastel(5), 1.75),
            Place::Approvals,
            cx,
        )
        .aside((count > 0).then_some(Aside::Waiting(count)))
    }

    fn attendance_row(&self, cx: &Context<Self>) -> NavRow {
        self.nav_row(
            "attendance",
            text("attendance.title"),
            IconTile::new(Icon::new(AppIcon::Clock), app_tokens(cx).pastel(1), 1.75),
            Place::Attendance,
            cx,
        )
    }

    fn sales_row(&self, cx: &Context<Self>) -> NavRow {
        self.nav_row(
            "sales",
            text("sales.title"),
            IconTile::new(
                Icon::new(AppIcon::TrendingUp),
                app_tokens(cx).pastel(2),
                1.75,
            ),
            Place::Sales,
            cx,
        )
    }

    fn goals_row(&self, cx: &Context<Self>) -> NavRow {
        self.nav_row(
            "goals",
            text("goal.title"),
            IconTile::new(Icon::new(AppIcon::Target), app_tokens(cx).pastel(3), 1.75),
            Place::Goals,
            cx,
        )
    }

    fn project_row(&self, project: &Project, cx: &Context<Self>) -> NavRow {
        self.nav_row(
            ("project", project.id.0),
            &project.name,
            IconTile::new(
                Icon::new(if project.is_private() || project.is_restricted {
                    AppIcon::Lock
                } else {
                    AppIcon::FolderKanban
                }),
                app_tokens(cx).pastel(project.id.0 + 1),
                1.75,
            ),
            Place::Tasks(Scope::Project(project.id)),
            cx,
        )
        .menu(self.project_menu(project, cx))
    }

    fn is_project_here(&self, id: ProjectId, cx: &App) -> bool {
        self.base(cx) == Place::Tasks(Scope::Project(id))
    }

    pub(super) fn conversation_row(&self, chat: &Conversation, cx: &Context<Self>) -> NavRow {
        let mut presence = None;
        let leading = match chat.kind {
            ConversationKind::Channel | ConversationKind::Group => {
                conversation_tile(chat, 1.75, cx).into_any_element()
            }
            ConversationKind::Direct(member) => {
                let surface = if self.is_on_screen(chat.id) {
                    cx.theme().sidebar_accent
                } else {
                    app_tokens(cx).frame[0]
                };
                let data = self.workspace.read(cx);
                let member = data.member(member);
                presence = member.map(|member| self.availability(member, cx));
                div()
                    .children(member.map(|member| {
                        PersonToken::new(member)
                            .size(TokenSize::Medium)
                            .presence(data, surface)
                    }))
                    .into_any_element()
            }
        };
        let (is_unread, mentions) = self.news(chat, cx);
        let can_arrange = self.workspace.read(cx).can_arrange(chat);
        self.nav_row(
            ("conversation", chat.id.0),
            &chat.name,
            leading,
            Place::Conversation(chat.id),
            cx,
        )
        .open(self.is_on_screen(chat.id))
        .detail(presence)
        .muted(chat.is_muted())
        .aside(self.has_hidden_draft(chat.id, cx).then_some(Aside::Draft))
        .unread(is_unread, mentions)
        .menu(can_arrange.then(|| Self::row_menu(chat.id, cx)))
    }
}

fn section_of(group: Shelf) -> Option<SectionId> {
    match group {
        Shelf::Section(id) => Some(id),
        _ => None,
    }
}

fn quiet_line(words: &str, cx: &App) -> Div {
    div()
        .px_2()
        .type_meta()
        .text_color(cx.theme().muted_foreground)
        .child(text(words))
}

fn heading_id(group: Shelf) -> (&'static str, u64) {
    match group {
        Shelf::Starred => ("starred-heading", 0),
        Shelf::Section(id) => ("section-heading", id.0),
        Shelf::Channels => ("channels-heading", 0),
        Shelf::Projects => ("projects-heading", 0),
        Shelf::Chats => ("chats-heading", 0),
    }
}
