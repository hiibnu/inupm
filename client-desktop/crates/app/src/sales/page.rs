//! The page with every deal. Nothing tells of a change, so it asks again and
//! again while somebody sees it.

mod parts;

use std::{collections::HashMap, rc::Rc, time::Duration};

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
        scroll::ScrollableElement,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{
    Capability, MemberId, Moment, Permission, ProjectId, Query, Workspace, WorkspaceId, deal_due,
};
use inupm_protocol::{ContactId, Deal, DealFacts, DealId, DealStage, Sales, SalesContact};
use inupm_ui::{
    Returns, Sight, TypeScale, app_tokens, choose, date_label, notice, soft_input, text, text_with,
    text_with_all, undo_button,
};

use super::{
    change_words, complain,
    contacts::ContactsView,
    form::DealForm,
    is_doubtful,
    numbers::{Sum, render_numbers},
    people::PeopleForm,
    problem_line, stage_label, stage_tint, stages, value_label,
};
use crate::{
    members::request_words,
    pages,
    remote::{Failure, Remote},
    shell::Form,
};
use parts::{Order, Part};

const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// Rows before a button shows more.
const ROWS: usize = 100;

/// Identifies the notification of a deal that was deleted.
struct Deleted;

pub enum SalesEvent {
    OpenProject(ProjectId),
}

/// Whom the company speaks to, by ID.
type People<'a> = HashMap<ContactId, &'a SalesContact>;

pub struct SalesView {
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    part: Part,
    contacts: Entity<ContactsView>,
    order: Order,
    /// Only deals in this stage are listed.
    stage: Option<DealStage>,
    /// Only deals with these words are listed.
    search: Entity<InputState>,
    most: usize,
    /// Why what is shown may be old or missing.
    failure: Option<Failure>,
    /// What the server is asked to change just now. Mostly one, but an undo
    /// does not wait for it.
    busy: Vec<(u64, DealId, Task<()>)>,
    /// The number of the last change, because a deal may have two at once.
    turn: u64,
    /// Goes on asking while someone sees the page.
    looking: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

impl Focusable for SalesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<SalesEvent> for SalesView {}

/// The rows come from the server each time, so there is nothing to return to.
impl Returns for SalesView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        Vec::new()
    }

    fn return_to(&mut self, _: &[Sight], _: &mut Context<Self>) {}
}

impl SalesView {
    pub fn new(
        workspace: Entity<Workspace>,
        remote: Entity<Remote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(text("sales.search")));
        let subscriptions = [
            cx.observe(&remote, |_, _, cx| cx.notify()),
            cx.observe(&workspace, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.most = ROWS;
                    cx.notify();
                }
            }),
        ];
        let contacts =
            cx.new(|cx| ContactsView::new(workspace.clone(), remote.clone(), window, cx));
        Self {
            workspace,
            remote,
            part: Part::Deals,
            contacts,
            order: Order::Newest,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            stage: None,
            search,
            most: ROWS,
            failure: None,
            busy: Vec::new(),
            turn: 0,
            looking: None,
            _subscriptions: subscriptions,
        }
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| {
            search.set_placeholder(text("sales.search"), window, cx);
        });
        self.contacts
            .update(cx, |contacts, cx| contacts.refresh_text(window, cx));
        cx.notify();
    }

    pub fn set_shown(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        match (is_shown, self.looking.is_some()) {
            (true, false) => self.look(cx),
            (false, true) => self.looking = None,
            _ => {}
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.looking = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, cx| this.remote.update(cx, Remote::ask_sales));
                // An error means that the page closed.
                let Ok(asked) = asked else {
                    return;
                };
                let failure = asked.await.err();
                let told = this.update(cx, |this, cx| {
                    if this.failure != failure {
                        this.failure = failure;
                        cx.notify();
                    }
                });
                if told.is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    fn sales<'a>(&self, cx: &'a App) -> Option<&'a Sales> {
        let data = self.workspace.read(cx);
        let sales = self.remote.read(cx).sales(data.id());
        sales.filter(|_| data.sees_sales())
    }

    /// An older server knows neither contacts nor days.
    fn has_contacts(&self, cx: &App) -> bool {
        self.workspace.read(cx).offers(Capability::SalesContacts)
    }

    fn shown(&self, cx: &App) -> Part {
        if self.has_contacts(cx) {
            self.part
        } else {
            Part::Deals
        }
    }

    fn people<'a>(&self, cx: &'a App) -> People<'a> {
        let contacts = self.remote.read(cx);
        let contacts = contacts.sales_contacts(self.workspace.read(cx).id());
        let contacts = contacts.unwrap_or_default().iter();
        contacts.map(|it| (it.id, it)).collect()
    }

    fn deal(&self, id: DealId, cx: &App) -> Option<Deal> {
        let mut deals = self.sales(cx)?.deals.iter();
        deals.find(|it| it.id == id).cloned()
    }

    /// Waits for a change. `then` also hears why it did not work.
    fn wait(
        &mut self,
        id: DealId,
        asked: Task<Result<(), Failure>>,
        then: impl FnOnce(Option<Failure>, &mut Window, &mut Context<Self>) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.turn += 1;
        let turn = self.turn;
        let asking = cx.spawn_in(window, async move |this, cx| {
            let failure = asked.await.err();
            // An error means that the page closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.busy.retain(|it| it.0 != turn);
                // Someone else may have been faster.
                if failure.is_some() && this.looking.is_some() {
                    this.look(cx);
                }
                cx.notify();
                then(failure, window, cx);
            });
        });
        self.busy.push((turn, id, asking));
        cx.notify();
    }

    fn set_stage(
        &mut self,
        id: DealId,
        stage: DealStage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let deal = self.deal(id, cx).filter(|it| it.facts.stage != stage);
        let Some(Deal { facts: from, .. }) = deal.filter(|_| self.busy.is_empty()) else {
            return;
        };
        // The row goes to the top, or out of sight.
        self.focus.focus(window, cx);
        let to = DealFacts {
            stage,
            ..from.clone()
        };
        let of = self.workspace.read(cx).id();
        let asked = self.remote.update(cx, |remote, cx| {
            remote.save_deal(of, id, to, Some(from), cx)
        });
        let then = |failure: Option<Failure>, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(failure) = failure {
                complain(failure, window, cx);
            }
        };
        self.wait(id, asked, then, window, cx);
    }

    fn delete(&mut self, id: DealId, window: &mut Window, cx: &mut Context<Self>) {
        let deal = self.deal(id, cx).filter(|_| self.busy.is_empty());
        let Some(Deal { facts, .. }) = deal else {
            return;
        };
        self.focus.focus(window, cx);
        let of = self.workspace.read(cx).id();
        let asked = self.remote.update(cx, |remote, cx| {
            remote.delete_deal(of, id, facts.clone(), cx)
        });
        let then = move |failure, window: &mut Window, cx: &mut Context<Self>| {
            let words = match failure {
                None => text_with("sales.deleted", "name", &facts.title),
                Some(failure) if is_doubtful(failure) => change_words(failure),
                Some(failure) => return complain(failure, window, cx),
            };
            offer_undo(words, (of, id), facts, window, cx);
        };
        self.wait(id, asked, then, window, cx);
    }

    fn restore(
        &mut self,
        (of, id): (WorkspaceId, DealId),
        facts: DealFacts,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let asked = self.remote.update(cx, |remote, cx| {
            remote.save_deal(of, id, facts.clone(), None, cx)
        });
        let then = move |failure, window: &mut Window, cx: &mut Context<Self>| match failure {
            None => {}
            // Nothing else here knows what the deal was.
            Some(failure) if is_doubtful(failure) => {
                offer_undo(change_words(failure), (of, id), facts, window, cx);
            }
            Some(failure) => complain(failure, window, cx),
        };
        self.wait(id, asked, then, window, cx);
    }

    fn open_form(&self, known: Option<Deal>, window: &mut Window, cx: &mut Context<Self>) {
        let (title, confirm) = if known.is_some() {
            ("sales.edit", "sales.save")
        } else {
            ("sales.new", "sales.add")
        };
        let (workspace, remote) = (self.workspace.clone(), self.remote.clone());
        let form = cx.new(|cx| DealForm::new(workspace, remote, known, window, cx));
        let (begin, asking) = (form.clone(), form.clone());
        Form {
            title: text(title),
            confirm,
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                begin.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                form.update(cx, |form, cx| form.send(window, cx));
                false
            }),
        }
        .open_with(move |cx| asking.read(cx).asking.is_some(), window, cx);
    }

    fn open_people(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sales) = self.sales(cx).cloned() else {
            return;
        };
        let remote = self.remote.clone();
        let form = cx.new(|cx| PeopleForm::new(&self.workspace, remote, &sales, window, cx));
        let (begin, asking) = (form.clone(), form.clone());
        Form {
            title: text("sales.people"),
            confirm: "sales.save",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                begin.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                form.update(cx, |form, cx| form.send(window, cx));
                false
            }),
        }
        .open_with(move |cx| asking.read(cx).asking.is_some(), window, cx);
    }

    // Drawing

    fn render_header(&self, is_known: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let may_choose = self.workspace.read(cx).may(Permission::ManageMembers);
        let tint = app_tokens(cx).pastel(2);
        pages::header(
            AppIcon::TrendingUp,
            tint,
            text("sales.title"),
            text("sales.hint"),
            cx,
        )
        .children((is_known && may_choose).then(|| {
            Button::new("sales-people")
                .outline()
                .large()
                .border_color(cx.theme().border)
                .icon(AppIcon::UsersRound)
                .label(text("sales.people"))
                .on_click(cx.listener(|this, _, window, cx| this.open_people(window, cx)))
        }))
        .children(is_known.then(|| {
            let button = Button::new("new-deal")
                .primary()
                .large()
                .icon(IconName::Plus);
            match self.shown(cx) {
                Part::Deals => button
                    .label(text("sales.new"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_form(None, window, cx))),
                Part::Contacts => {
                    let contacts = self.contacts.clone();
                    button
                        .label(text("sales.new_contact"))
                        .on_click(move |_, window, cx| {
                            contacts.update(cx, |it, cx| it.open_form(None, window, cx));
                        })
                }
            }
        }))
    }

    /// One row for each stage, which lists only its deals when it is chosen.
    fn render_stages(&self, deals: &[Deal], cx: &Context<Self>) -> impl IntoElement + use<> {
        let sums = DealStage::ALL.map(|stage| (stage, Sum::of(deals, |it| it == stage)));
        let largest = sums.iter().map(|(_, sum)| sum.value).max().unwrap_or(0);
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let (active, ring) = (theme.list_active, theme.ring);
        let rows = sums.into_iter().zip(0_usize..).map(|((stage, sum), ix)| {
            let is_chosen = self.stage == Some(stage);
            let (name, count, value) = (stage_label(stage), sum.label(), value_label(sum.value));
            let share = (sum.value * 100).checked_div(largest).unwrap_or(0);
            let share = f32::from(u8::try_from(share).unwrap_or(100)) / 100.;
            let bar = div()
                .flex_1()
                .min_w(rems(3.))
                .h(rems(0.5))
                .rounded_full()
                .overflow_hidden()
                .bg(muted.opacity(0.16))
                .child(
                    div()
                        .h_full()
                        .w(relative(share))
                        .rounded_full()
                        .bg(app_tokens(cx).pastel(stage_tint(stage)).ink.opacity(0.7)),
                );
            h_flex()
                .id(("sales-stage", ix))
                .test_support()
                .role(Role::ListBoxOption)
                .aria_label(format!("{name}, {count}, {value}"))
                .aria_selected(is_chosen)
                .focusable()
                .tab_index(0)
                .min_h(rems(2.75))
                .px_3()
                .gap_4()
                .rounded(rems(0.75))
                .border_1()
                .border_color(theme.transparent)
                .focus_visible(move |style| style.border_color(ring))
                .cursor_pointer()
                .type_row()
                .map(|row| {
                    if is_chosen {
                        row.bg(active)
                    } else {
                        row.hover(move |style| style.bg(hover))
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.stage = if is_chosen { None } else { Some(stage) };
                    this.most = ROWS;
                    cx.notify();
                }))
                .child(div().flex_none().w(rems(7.)).child(name))
                .child(bar)
                .child(
                    div()
                        .flex_none()
                        .w(rems(5.))
                        .text_right()
                        .tabular()
                        .text_color(muted)
                        .child(count),
                )
                .child(
                    div()
                        .flex_none()
                        .w(rems(11.))
                        .text_right()
                        .tabular()
                        .child(value),
                )
        });
        let rows: Vec<_> = rows.collect();
        v_flex()
            .id("sales-stages")
            .role(Role::ListBox)
            .aria_label(text("sales.per_stage"))
            .child(heading(text("sales.per_stage")))
            .children(rows)
    }

    fn render_deals(&self, deals: &[Deal], cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let query = Query::new(&self.search.read(cx).value());
        let listed = deals.iter();
        let listed = listed.filter(|it| self.stage.is_none_or(|stage| it.facts.stage == stage));
        let people = self.people(cx);
        let listed = listed.filter(|it| {
            let contact = contact_name(&it.facts, &people);
            query.is_blank() || is_found(&query, &it.facts, contact, data)
        });
        let mut listed: Vec<_> = listed.collect();
        let has_contacts = self.has_contacts(cx);
        if has_contacts && self.order == Order::Due {
            listed.sort_by_key(|it| {
                let due = it.facts.due.filter(|_| it.facts.stage.is_open());
                due.map_or(u32::MAX, deal_due)
            });
        }
        let rows = listed.iter().take(self.most);
        let rows: Vec<_> = rows
            .map(|deal| self.render_deal(deal, &people, cx))
            .collect();
        let title = match self.stage {
            Some(stage) => text_with("sales.only", "stage", &stage_label(stage)),
            None => text("sales.all"),
        };
        let none = listed.is_empty().then(|| {
            let words = match self.stage {
                _ if !deals.is_empty() && !query.is_blank() => "sales.none_found",
                Some(_) => "sales.none_here",
                None => "sales.none",
            };
            div()
                .id("no-deals")
                .test_support()
                .role(Role::Note)
                .aria_label(text(words))
                .px_3()
                .type_row()
                .text_color(cx.theme().muted_foreground)
                .child(text(words))
        });
        let more = (listed.len() > self.most).then(|| {
            Button::new("more-deals")
                .outline()
                .border_color(cx.theme().border)
                .label(text("sales.more"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.most += ROWS;
                    cx.notify();
                }))
        });
        let order = has_contacts.then(|| self.render_order(cx));
        let search = h_flex().flex_wrap().gap_2().px_3().pb_2().child(
            div()
                .id("sales-search")
                .test_support()
                .w(rems(24.))
                .max_w_full()
                .child(
                    soft_input(&self.search, cx)
                        .large()
                        .cleanable(true)
                        .aria_label(text("sales.search"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
        );
        let search = search.children(order);
        let rows = v_flex()
            .id("deals")
            .role(Role::List)
            .aria_label(title.clone())
            .children(rows);
        v_flex()
            .child(heading(title))
            .children((!deals.is_empty()).then_some(search))
            .children(none)
            .child(rows)
            .children(more.map(|more| h_flex().px_3().pt_2().child(more)))
    }

    fn render_deal(&self, deal: &Deal, people: &People, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = deal.id;
        let muted = cx.theme().muted_foreground;
        let title = SharedString::from(&deal.facts.title);
        let client = SharedString::from(&deal.facts.client);
        let owner = data.member(MemberId::from(deal.facts.owner));
        let owner = owner.map_or_else(|| text("sales.nobody"), |it| (&it.name).into());
        let since = date_label(data.moment_of(deal.since), data.now());
        let since = text_with("sales.since", "date", &since);
        let value = value_label(deal.facts.value);
        let stage = stage_label(deal.facts.stage);
        let contact = SharedString::from(contact_name(&deal.facts, people).to_owned());
        let project = deal.facts.project.and_then(|it| data.project(it.into()));
        let project = project.map_or_default(|it| SharedString::from(&it.name));
        let below = [client, contact, project, owner, since].into_iter();
        let below: Vec<_> = below.filter(|it| !it.is_empty()).collect();
        let below = below.join(" · ");
        let due = deal.facts.due.map(deal_due).map(|day| {
            let is_late = deal.facts.stage.is_open() && day < data.now().day();
            let words = if is_late { "sales.late" } else { "sales.until" };
            let by = date_label(Moment::new(day, 12, 0), data.now());
            (text_with(words, "date", &by), is_late)
        });
        let label = due
            .iter()
            .map(|it| &it.0)
            .fold(below.clone(), |all, due| format!("{all}, {due}"));
        let label = format!("{title}, {label}, {value}, {stage}");
        let due = due.map(|(words, is_late)| {
            let color = if is_late { cx.theme().danger } else { muted };
            div().flex_none().text_color(color).child(words)
        });
        h_flex()
            .id(("deal", id.get()))
            .test_support()
            .role(Role::ListItem)
            .aria_label(label)
            .min_h(rems(3.75))
            .px_3()
            .py_1p5()
            .gap_4()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .type_row()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(title.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .type_meta()
                            .tabular()
                            .child(div().min_w_0().truncate().text_color(muted).child(below))
                            .children(due),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w(rems(11.))
                    .text_right()
                    .type_row()
                    .tabular()
                    .child(value),
            )
            .child(
                h_flex()
                    .flex_none()
                    .w(rems(9.))
                    .child(self.render_stage(deal, &title, cx)),
            )
            .child(self.render_menu(deal, &title, cx))
            .into_any_element()
    }

    fn render_stage(
        &self,
        deal: &Deal,
        title: &SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, current) = (deal.id, deal.facts.stage);
        let (name, view) = (stage_label(current), cx.weak_entity());
        let tint = app_tokens(cx).pastel(stage_tint(current));
        let is_waiting = self.busy.iter().any(|it| it.1 == id);
        let label = text_with_all("sales.stage_of", &[("name", title), ("stage", &name)]);
        Button::new(("deal-stage", id.get()))
            .ghost()
            .disabled(!self.busy.is_empty())
            .loading(is_waiting)
            .accessibility_label(label)
            .child(
                h_flex()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded(rems(0.5))
                    .bg(tint.fill)
                    .text_color(tint.ink)
                    .child(name)
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .dropdown_menu(move |menu, _, _| {
                let view = view.clone();
                choose(menu, &stages(), current, move |stage, window, cx| {
                    let view = view.clone();
                    // The menu first gives the keyboard back.
                    window.defer(cx, move |window, cx| {
                        // An error means that the page closed.
                        _ = view.update(cx, |this, cx| this.set_stage(id, stage, window, cx));
                    });
                })
            })
    }

    fn render_menu(
        &self,
        deal: &Deal,
        title: &SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, view) = (deal.id, cx.weak_entity());
        let data = self.workspace.read(cx);
        let project = deal.facts.project;
        let has_project = project.is_some_and(|it| data.project(it.into()).is_some());
        let label = text_with("channel.menu_of", "name", title);
        Button::new(("deal-menu", id.get()))
            .ghost()
            .size(rems(2.))
            .icon(IconName::Ellipsis)
            .disabled(!self.busy.is_empty())
            .accessibility_label(label.clone())
            .tooltip(label)
            .dropdown_menu(move |menu, _, _| {
                let item =
                    |label: &str, then: fn(&mut Self, DealId, &mut Window, &mut Context<Self>)| {
                        let view = view.clone();
                        PopupMenuItem::new(text(label)).on_click(move |_, window, cx| {
                            let view = view.clone();
                            // The menu first gives the keyboard back.
                            window.defer(cx, move |window, cx| {
                                // An error means that the page closed.
                                _ = view.update(cx, |this, cx| then(this, id, window, cx));
                            });
                        })
                    };
                menu.item(item("sales.edit_more", |this, id, window, cx| {
                    if let Some(deal) = this.deal(id, cx) {
                        this.open_form(Some(deal), window, cx);
                    }
                }))
                .when(has_project, |menu| {
                    menu.item(item("sales.open_project", |this, id, _, cx| {
                        let project = this.deal(id, cx).and_then(|it| it.facts.project);
                        if let Some(project) = project {
                            cx.emit(SalesEvent::OpenProject(project.into()));
                        }
                    }))
                })
                .separator()
                .item(item("sales.delete", |this, id, window, cx| {
                    this.delete(id, window, cx);
                }))
            })
    }

    fn render_problem(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let words = match self.failure? {
            Failure::Unreachable => text("sales.offline"),
            Failure::Failing | Failure::Malformed => text("sales.failing"),
            other => request_words(other),
        };
        let again = Button::new("sales-again")
            .outline()
            .border_color(cx.theme().border)
            .label(text("sales.again"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.failure = None;
                this.look(cx);
                cx.notify();
            }));
        Some(
            v_flex()
                .px_3()
                .gap_3()
                .child(problem_line("sales-problem", words, cx))
                .child(h_flex().child(again)),
        )
    }
}

/// Whom to speak to, if that is known.
fn contact_name<'a>(facts: &'a DealFacts, people: &People<'a>) -> &'a str {
    let person = facts.person.and_then(|it| people.get(&it));
    person.map_or(&facts.contact, |it| &it.facts.name)
}

/// Looks at everything that the row of a deal says in words.
fn is_found(query: &Query, facts: &DealFacts, contact: &str, data: &Workspace) -> bool {
    let project = facts.project.and_then(|it| data.project(it.into()));
    let project: &str = project.map_or("", |it| &it.name);
    let owner = data.member(MemberId::from(facts.owner));
    let owner: &str = owner.map_or("", |it| &it.name);
    let DealFacts { title, client, .. } = facts;
    let all = format!("{title} {client} {contact} {project} {owner}");
    query.score(&all).is_some()
}

/// Bringing back a deal that was never deleted does no harm.
fn offer_undo(
    words: SharedString,
    (of, id): (WorkspaceId, DealId),
    facts: DealFacts,
    window: &mut Window,
    cx: &mut Context<SalesView>,
) {
    let page = cx.weak_entity();
    let undo = notice(move || words.clone())
        .id1::<Deleted>(("deal-deleted", id.get()))
        .action(undo_button("undo-deal", move |window, cx| {
            // An error means that the page closed.
            _ = page.update(cx, |page, cx| {
                page.restore((of, id), facts.clone(), window, cx);
            });
        }))
        .autohide(true);
    window.push_notification(undo, cx);
}

fn heading(title: SharedString) -> impl IntoElement {
    div()
        .px_3()
        .pb_1()
        .type_row()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

impl Render for SalesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sales = self.sales(cx);
        let part = self.shown(cx);
        let deals = sales.filter(|_| part == Part::Deals);
        let contacts = sales.filter(|_| part == Part::Contacts);
        let contacts = contacts.map(|_| self.contacts.clone());
        let parts = sales.filter(|_| self.has_contacts(cx));
        let parts = parts.map(|_| self.render_parts(cx));
        let is_loading = sales.is_none() && self.failure.is_none();
        let muted = cx.theme().muted_foreground;
        let body = v_flex()
            .px_3()
            .pt_2()
            .pb_8()
            .gap_6()
            .children(self.render_problem(cx))
            .children(deals.map(|it| render_numbers(&it.deals, cx)))
            .children(deals.map(|it| self.render_stages(&it.deals, cx)))
            .children(deals.map(|it| self.render_deals(&it.deals, cx)))
            .children(contacts)
            .when(is_loading, |body| {
                body.child(div().px_3().child(Spinner::new().color(muted)))
            });
        v_flex()
            .id("sales-page")
            .test_support()
            .size_full()
            .child(self.render_header(sales.is_some(), cx))
            .children(parts)
            .child(
                div()
                    .id("sales")
                    .track_focus(&self.focus)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("sales-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(body),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}
