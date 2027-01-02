//! Which workspace the window shows, and what covers it while someone signs in
//! or begins a new one.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, Focusable, FontWeight, InteractiveElement,
    IntoElement, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Task, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Access, Permission, Scope, Workspace, WorkspaceDraft, WorkspaceId};
use inupm_ui::{TypeScale, text, text_count, text_with_all};

use super::{
    Mode, Place, Session, Shell, TITLE_BAR, server::tell_to_stay, session::is_there,
    slash::Running, windows,
};
use crate::{
    apps::AppsView,
    attendance::AttendanceView,
    automation::RulesView,
    members::{MembersView, Side, access_label, open_invite},
    projects::ProjectsView,
    remote,
    sales::{SalesEvent, SalesView},
    update::tell_again,
    welcome::{Arrival, NewWorkspace, NewWorkspaceEvent, PasteLink, SignIn, SignInEvent, initial},
};

/// The pages that run the workspace, each built on first visit.
#[derive(Default)]
pub(super) struct Manage {
    pub rules: Option<Entity<RulesView>>,
    pub apps: Option<Entity<AppsView>>,
    pub members: Option<Entity<MembersView>>,
    pub projects: Option<Entity<ProjectsView>>,
    pub attendance: Option<Entity<AttendanceView>>,
    pub sales: Option<Entity<SalesView>>,
    pub cover: Option<Cover>,
    /// The server is asked to open a workspace. Dropping it drops the answer.
    pub entering: Option<Task<()>>,
    cover_scroll: ScrollHandle,
    /// Where someone was when they signed out, for each workspace.
    pub left: Vec<Session>,
    /// What was told while something covered the window. Whatever opens next
    /// clears the notices, so it is told once more.
    pub told_behind: Vec<&'static str>,
    /// A command of the composer whose form is open.
    pub running: Option<Running>,
}

/// What stands in the place of everything else.
pub(super) enum Cover {
    SignIn(Entity<SignIn>),
    New(Entity<NewWorkspace>),
    Link(Entity<PasteLink>),
    /// Everything of the account is being taken off this computer.
    Leaving,
    /// Nothing came from the server yet.
    Waiting,
}

impl Shell {
    // Pages

    /// The page of the people, once it was visited.
    pub fn members(&self) -> Option<&Entity<MembersView>> {
        self.manage.members.as_ref()
    }

    pub fn open_members(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Members, window, cx);
        if let Some(page) = &self.manage.members {
            page.update(cx, |page, cx| page.show(side, window, cx));
        }
    }

    pub fn open_attendance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Attendance, window, cx);
    }

    pub fn open_sales(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Sales, window, cx);
    }

    pub(super) fn invite_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_command();
        open_invite(
            &self.workspace,
            (Access::Member, None),
            None,
            |_| {},
            window,
            cx,
        );
    }

    pub(super) fn ensure_manage(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match place {
            Place::Automation => self.ensure_rules(window, cx),
            Place::Apps => self.ensure_apps(window, cx),
            Place::Projects => self.ensure_projects(window, cx),
            Place::Members if self.manage.members.is_none() => {
                let workspace = self.workspace.clone();
                let page = cx.new(|cx| MembersView::new(workspace, window, cx));
                self.manage.members = Some(page);
            }
            Place::Attendance if self.manage.attendance.is_none() => {
                let workspace = self.workspace.clone();
                self.manage.attendance = remote::current(cx)
                    .map(|remote| cx.new(|cx| AttendanceView::new(workspace, remote, cx)));
            }
            Place::Sales if self.manage.sales.is_none() => {
                let workspace = self.workspace.clone();
                if let Some(remote) = remote::current(cx) {
                    let page = cx.new(|cx| SalesView::new(workspace, remote, window, cx));
                    self.subscriptions.push(cx.subscribe_in(
                        &page,
                        window,
                        |this, _, event, window, cx| {
                            let SalesEvent::OpenProject(id) = *event;
                            this.open_tasks(Scope::Project(id), window, cx);
                        },
                    ));
                    self.manage.sales = Some(page);
                }
            }
            _ => {}
        }
        self.show_manage(cx);
    }

    /// Tells the pages that ask a server whether they are on screen.
    pub(super) fn show_manage(&self, cx: &mut Context<Self>) {
        let is_shown = |place| self.mode == Mode::Work && self.place == place;
        if let Some(page) = &self.manage.members {
            page.update(cx, |page, cx| page.set_shown(is_shown(Place::Members), cx));
        }
        if let Some(page) = &self.manage.apps {
            page.update(cx, |page, cx| page.set_shown(is_shown(Place::Apps), cx));
        }
        if let Some(page) = &self.manage.attendance {
            page.update(cx, |page, cx| {
                page.set_shown(is_shown(Place::Attendance), cx);
            });
        }
        if let Some(page) = &self.manage.sales {
            page.update(cx, |page, cx| page.set_shown(is_shown(Place::Sales), cx));
        }
    }

    /// Moves the keyboard to one of these pages, if it is the one on screen.
    pub(super) fn focus_manage(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let focus = match self.place {
            Place::Automation => self.manage.rules.as_ref().map(|it| it.focus_handle(cx)),
            Place::Apps => self.manage.apps.as_ref().map(|it| it.focus_handle(cx)),
            Place::Members => self.manage.members.as_ref().map(|it| it.focus_handle(cx)),
            Place::Projects => self.manage.projects.as_ref().map(|it| it.focus_handle(cx)),
            Place::Attendance => {
                let page = self.manage.attendance.as_ref();
                page.map(|it| it.focus_handle(cx))
            }
            Place::Sales => self.manage.sales.as_ref().map(|it| it.focus_handle(cx)),
            _ => None,
        };
        let is_there = focus.is_some();
        if let Some(focus) = focus {
            focus.focus(window, cx);
        }
        is_there
    }

    pub(super) fn render_manage(&self) -> Option<AnyElement> {
        let page = match self.place {
            Place::Automation => self.manage.rules.clone()?.into_any_element(),
            Place::Apps => self.manage.apps.clone()?.into_any_element(),
            Place::Members => self.manage.members.clone()?.into_any_element(),
            Place::Projects => self.manage.projects.clone()?.into_any_element(),
            Place::Attendance => self.manage.attendance.clone()?.into_any_element(),
            Place::Sales => self.manage.sales.clone()?.into_any_element(),
            _ => return None,
        };
        Some(div().size_full().child(page).into_any_element())
    }

    pub(super) fn refresh_manage(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(projects) = &self.manage.projects {
            projects.update(cx, |projects, cx| projects.refresh_text(window, cx));
        }
        if let Some(members) = &self.manage.members {
            members.update(cx, |members, cx| members.refresh_text(window, cx));
        }
        if let Some(sales) = &self.manage.sales {
            sales.update(cx, |sales, cx| sales.refresh_text(window, cx));
        }
    }

    // Switching

    /// Shows another workspace. Everything on screen belongs to the old one, so
    /// the window begins anew.
    pub fn switch_workspace(
        &mut self,
        id: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.read(cx).id() == id {
            return;
        }
        if let Some(remote) = remote::current(cx) {
            self.switch_on_server(&remote, id, window, cx);
            return;
        }
        self.replace_workspace(window, cx, |workspace| {
            workspace.switch_workspace(id);
        });
    }

    pub(super) fn replace_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace),
    ) {
        self.replace_workspace_with(window, cx, |workspace, _| change(workspace));
    }

    pub(super) fn replace_workspace_with(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace, &mut Context<Workspace>),
    ) {
        self.close_everything(window, cx);
        let workspace = self.workspace.clone();
        workspace.update(cx, |workspace, cx| {
            change(workspace, cx);
            cx.notify();
        });
        let left = std::mem::take(&mut self.manage.left);
        let told = std::mem::take(&mut self.manage.told_behind);
        let returning = &mut self.returning;
        let (is_behind, turns) = (returning.is_behind, returning.turns.take());
        let was = returning.window.take();
        // Takes every view, panel, and step of the history with it.
        *self = Self::build(workspace, None, window, cx);
        // The server may have brought the workspace before anyone came.
        self.returning.is_behind = is_behind;
        self.returning.turns = turns;
        self.returning.window = was;
        self.manage.left = left;
        self.follow_session(window, cx);
        self.focus_main(window, cx);
        self.name_window(window, cx);
        for words in told {
            // The window shows notices only once it is complete.
            cx.defer_in(window, move |_, window, cx| tell_to_stay(words, window, cx));
        }
        tell_again(cx);
        cx.notify();
    }

    /// Keeps what is typed, and closes whatever belongs to this workspace.
    fn close_everything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish(window, cx);
        windows::close_apart(cx);
        window.close_all_dialogs(cx);
        window.clear_notifications(cx);
        self.untell_all(cx);
    }

    // The account

    pub fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(remote) = remote::current(cx) {
            self.sign_out_of_server(&remote, window, cx);
            return;
        }
        // Before anything closes.
        let session = self.session(window, cx).place_alone();
        self.replace_workspace(window, cx, |workspace| {
            workspace.sign_out();
        });
        self.keep_left(session);
        self.show_sign_in(window, cx);
    }

    /// Whether something stands in the place of the workspace.
    pub fn is_covered(&self) -> bool {
        self.manage.cover.is_some()
    }

    /// Leaves the steps to a new workspace, because someone goes on elsewhere,
    /// for example from a notice. Signing in stays.
    pub(super) fn drop_new_workspace(&mut self) {
        self.manage.cover = self
            .manage
            .cover
            .take()
            .filter(|cover| !matches!(cover, Cover::New(_) | Cover::Link(_)));
        self.manage.entering = None;
    }

    pub(super) fn show_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| SignIn::new(self.workspace.clone(), window, cx));
        cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            SignInEvent::Done(arrival) => this.come_in(arrival, window, cx),
            SignInEvent::Back => this.drop_cover(window, cx),
        })
        .detach();
        view.focus_handle(cx).focus(window, cx);
        self.cover(Cover::SignIn(view), cx);
    }

    /// Covers everything until there is something from the server to show.
    pub(super) fn wait_for_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.cover(Cover::Waiting, cx);
    }

    pub(super) fn waits_for_server(&self) -> bool {
        matches!(self.manage.cover, Some(Cover::Waiting))
    }

    /// Shows the workspace that someone chose, as they left it.
    fn come_in(&mut self, arrival: &Arrival, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_workspace(window, cx, |workspace| arrival.arrive(workspace));
        let data = self.workspace.read(cx);
        let (id, is_in) = (data.id(), data.is_signed_in());
        if !is_in {
            self.show_sign_in(window, cx);
            return;
        }
        let left = &mut self.manage.left;
        if let Some(ix) = left.iter().position(|it| it.workspace() == Some(id)) {
            let session = left.swap_remove(ix);
            self.take_up(&session, window, cx);
            self.focus_main(window, cx);
        }
    }

    /// Keeps where someone was until they are back.
    pub(super) fn keep_left(&mut self, session: Session) {
        let left = &mut self.manage.left;
        left.retain(|it| it.workspace() != session.workspace());
        left.push(session);
    }

    /// Where whoever signed out of the open workspace was.
    pub(super) fn left_session(&self, cx: &App) -> Option<&Session> {
        let id = self.workspace.read(cx).id();
        let is_out = matches!(
            self.manage.cover,
            Some(Cover::SignIn(_) | Cover::Waiting | Cover::Leaving)
        );
        let mut left = self.manage.left.iter().filter(|_| is_out);
        left.find(|it| it.workspace() == Some(id))
    }

    /// Asks for what a new workspace needs, in three steps.
    pub fn open_new_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| NewWorkspace::new(self.workspace.clone(), None, window, cx));
        cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            NewWorkspaceEvent::Cancelled => this.drop_cover(window, cx),
            NewWorkspaceEvent::Stopped => this.manage.entering = None,
            NewWorkspaceEvent::Done(draft) => match remote::current(cx) {
                Some(remote) => this.create_on_server(&remote, draft, window, cx),
                None => this.create_workspace(draft, window, cx),
            },
        })
        .detach();
        view.focus_handle(cx).focus(window, cx);
        self.cover(Cover::New(view), cx);
    }

    fn create_workspace(
        &mut self,
        draft: &WorkspaceDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_workspace(window, cx, |workspace| {
            // The steps checked the draft already.
            _ = workspace.create_workspace(draft);
        });
    }

    /// Keeps the keyboard on the cover while there is one.
    pub(super) fn focus_cover(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let focus = match &self.manage.cover {
            Some(Cover::SignIn(view)) => view.focus_handle(cx),
            Some(Cover::New(view)) => view.focus_handle(cx),
            Some(Cover::Link(view)) => view.focus_handle(cx),
            Some(Cover::Waiting | Cover::Leaving) => self.focus.clone(),
            None => return false,
        };
        focus.focus(window, cx);
        true
    }

    pub(super) fn cover(&mut self, cover: Cover, cx: &mut Context<Self>) {
        self.manage.cover = Some(cover);
        self.manage.cover_scroll = ScrollHandle::new();
        self.manage.entering = None;
        cx.notify();
    }

    /// Shows the workspace again.
    pub(super) fn drop_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.manage.cover = None;
        self.manage.entering = None;
        self.focus_main(window, cx);
        cx.notify();
    }

    pub(super) fn render_cover(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let cover = self.manage.cover.as_ref()?;
        // These have no field of their own, and Tab goes on from what has the
        // keyboard only if it is on screen.
        let is_bare = matches!(cover, Cover::Waiting | Cover::Leaving);
        let view = match cover {
            Cover::SignIn(view) => view.clone().into_any_element(),
            Cover::New(view) => view.clone().into_any_element(),
            Cover::Link(view) => view.clone().into_any_element(),
            Cover::Waiting => self.render_waiting(cx),
            Cover::Leaving => Self::render_leaving(cx),
        };
        Some(
            v_flex()
                .id("cover")
                .when(is_bare, |cover| cover.track_focus(&self.focus))
                .size_full()
                .child(
                    TitleBar::new()
                        .on_close_window(Self::on_close_button(cx))
                        .h(TITLE_BAR)
                        .border_b_0()
                        .bg(cx.theme().transparent),
                )
                // The kit scrolls to what Tab reaches only next to its scrollbar.
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .vertical_scrollbar(&self.manage.cover_scroll)
                        .child(
                            div()
                                .id("cover-scroll")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&self.manage.cover_scroll)
                                .child(
                                    v_flex()
                                        .min_h_full()
                                        .items_center()
                                        .justify_center()
                                        .px_6()
                                        .pt_2()
                                        .pb(TITLE_BAR)
                                        .child(view),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    // The menu at the top of the sidebar

    pub(super) fn render_workspace_name(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let data = self.workspace.read(cx);
        let name = SharedString::from(data.name());
        let count = data.members().len() as u64;
        let below = text_count("nav.one_member", "nav.members", count);
        let has_news = remote::workspaces(data, cx)
            .iter()
            .any(|other| !other.is_open && other.unread > 0);
        let label = text_with_all("workspace.menu", &[("name", &name)]);
        let shell = cx.weak_entity();
        let button = Button::new("workspace-menu")
            .ghost()
            .w_full()
            .h(rems(3.5))
            .px_2()
            .accessibility_label(label)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .child(initial(&name, 2.625, cx).type_heading())
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(
                                div()
                                    .max_w_full()
                                    .type_row()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(name),
                            )
                            .child(div().type_meta().text_color(muted).child(below)),
                    )
                    .when(has_news, |line| {
                        line.child(
                            div()
                                .flex_none()
                                .size(rems(0.5))
                                .rounded_full()
                                .bg(theme.link),
                        )
                    })
                    .child(
                        Icon::new(IconName::ChevronsUpDown)
                            .xsmall()
                            .text_color(muted),
                    ),
            )
            .dropdown_menu(move |menu, _, cx| {
                let Some(this) = shell.upgrade() else {
                    return menu;
                };
                this.read(cx).fill_workspace_menu(menu, &shell, cx)
            });
        div().flex_none().w_full().px_2().pt_1().child(button)
    }

    fn fill_workspace_menu(
        &self,
        menu: gpui_kit::component::menu::PopupMenu,
        shell: &gpui_kit::WeakEntity<Self>,
        cx: &App,
    ) -> gpui_kit::component::menu::PopupMenu {
        let data = self.workspace.read(cx);
        let run = |label: SharedString, then: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let shell = shell.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let shell = shell.clone();
                // The menu first gives the keyboard back.
                window.defer(cx, move |window, cx| {
                    // An error means the window closed.
                    _ = shell.update(cx, |shell, cx| then(shell, window, cx));
                });
            })
        };
        let menu = remote::workspaces(data, cx).into_iter().fold(
            menu.label(text("workspace.yours")),
            |menu, other| {
                let shell = shell.clone();
                let role = access_label(other.access);
                let label = if other.unread > 0 && !other.is_open {
                    let count = other.unread.to_string();
                    let values = [("name", &*other.name), ("role", &role), ("count", &count)];
                    text_with_all("workspace.with_news", &values)
                } else {
                    let values = [("name", &*other.name), ("role", &*role)];
                    text_with_all("workspace.with_role", &values)
                };
                menu.item(PopupMenuItem::new(label).checked(other.is_open).on_click(
                    move |_, window, cx| {
                        let shell = shell.clone();
                        window.defer(cx, move |window, cx| {
                            // An error means the window closed.
                            _ = shell.update(cx, |shell, cx| {
                                shell.switch_workspace(other.id, window, cx);
                            });
                        });
                    },
                ))
            },
        );
        let menu = menu
            .when(remote::can_create(data, cx), |menu| {
                menu.item(run(text("workspace.new"), Self::open_new_workspace))
            })
            .when(remote::current(cx).is_some(), |menu| {
                menu.item(run(text("workspace.paste_link"), Self::open_paste_link))
            })
            .separator()
            .when(data.can_rename(), |menu| {
                menu.item(run(text("workspace.rename"), Self::rename_workspace))
            })
            .when(data.may(Permission::InvitePeople), |menu| {
                menu.item(run(text("member.invite_menu"), Self::invite_people))
            })
            .when(data.may(Permission::SetUpProjects), |menu| {
                menu.item(run(text("project.create"), Self::open_new_project))
            });
        menu.when(is_there(Place::Members, data), |menu| {
            menu.item(run(text("member.page"), |shell, window, cx| {
                shell.open_members(Side::People, window, cx);
            }))
        })
        .when(is_there(Place::Automation, data), |menu| {
            menu.item(run(text("rule.page"), |shell, window, cx| {
                shell.open_rules(None, window, cx);
            }))
        })
        .when(is_there(Place::Apps, data), |menu| {
            menu.item(run(text("app.page"), Self::open_apps))
                .separator()
        })
        .when(Self::can_sign_out(data, cx), |menu| {
            menu.item(run(text("workspace.sign_out"), Self::sign_out))
        })
    }
}
