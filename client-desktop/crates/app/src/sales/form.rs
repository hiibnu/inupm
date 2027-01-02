//! The form that writes a deal down, or changes it.

use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    TestSupportExt, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::DropdownMenu,
        v_flex,
    },
    div, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{
    Amount, Capability, Dates, Due, MemberId, Moment, ProjectId, Workspace, WorkspaceId, deal_due,
    deal_due_on_wire,
};
use inupm_protocol::{
    ContactFacts, ContactId, Deal, DealFacts, DealId, DealStage, SalesContact, limits,
};
use inupm_tasks::{Calendar, DateField, Spot, menus::Floating, note_bounds};
use inupm_ui::{Choices, TypeScale, choose, decimal_mark, full_date_label, text, text_with};

use super::{change_words, owners, problem_line, project_label, projects, stage_label, stages};
use crate::{
    goals::{end_at, full_note},
    remote::{Remote, new_in_sales},
};

/// Contacts to choose from at once. Typing leaves those that fit.
const SUGGESTIONS: usize = 5;

/// What is missing or wrong.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lack {
    Client,
    Title,
    Value,
}

pub struct DealForm {
    of: WorkspaceId,
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    /// The same for every try, so that none makes a second deal.
    id: DealId,
    /// What is changed, as it was when the form opened.
    known: Option<DealFacts>,
    client: Entity<InputState>,
    title: Entity<InputState>,
    value: Entity<InputState>,
    contact: Entity<InputState>,
    /// Who the words in `contact` are, unless somebody typed them.
    person: Option<ContactId>,
    /// For whoever is not known yet. The same for every try with the same words.
    newcomer: ContactId,
    due: Option<u32>,
    spot: Spot,
    day_focus: FocusHandle,
    calendar: Option<Floating>,
    stage: DealStage,
    owner: MemberId,
    project: Option<ProjectId>,
    lack: Option<Lack>,
    problem: Option<SharedString>,
    /// The server is asked. Dropping it drops the answer.
    pub asking: Option<Task<()>>,
    _subscriptions: [Subscription; 9],
}

impl DealForm {
    pub fn new(
        workspace: Entity<Workspace>,
        remote: Entity<Remote>,
        known: Option<Deal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (id, known) = match known {
            Some(deal) => (deal.id, Some(deal.facts)),
            None => (new_in_sales(), None),
        };
        let whom = contact_words(known.as_ref(), &workspace, &remote, cx);
        let person_hint = if workspace.read(cx).offers(Capability::SalesContacts) {
            "sales.person_hint"
        } else {
            "sales.contact_hint"
        };
        let facts = known.as_ref();
        let mut field = |hint: &str, words: String| {
            let hint = text(hint);
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(words)
            })
        };
        let value = |it: &DealFacts| Amount::whole(it.value).label(decimal_mark());
        let client = field(
            "sales.client_hint",
            facts.map_or_default(|it| it.client.clone()),
        );
        let title = field(
            "sales.work_hint",
            facts.map_or_default(|it| it.title.clone()),
        );
        let value = field("sales.value_hint", facts.map_or_default(value));
        let contact = field(person_hint, whom);
        let subscriptions = [
            end_at(&client, limits::DEAL_CLIENT, window, cx),
            end_at(&title, limits::DEAL_TITLE, window, cx),
            end_at(&contact, limits::DEAL_CONTACT, window, cx),
            heed(&client, Lack::Client, cx),
            heed(&title, Lack::Title, cx),
            heed(&value, Lack::Value, cx),
            cx.subscribe(&contact, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.person = None;
                    this.newcomer = new_in_sales();
                    cx.notify();
                }
            }),
            // Whoever is new works there.
            cx.subscribe(&client, |this, _, event, _| {
                if matches!(event, InputEvent::Change) {
                    this.newcomer = new_in_sales();
                }
            }),
            cx.observe(&remote, |_, _, cx| cx.notify()),
        ];
        let data = workspace.read(cx);
        Self {
            of: data.id(),
            stage: facts.map_or(DealStage::Lead, |it| it.stage),
            owner: facts.map_or_else(|| data.me(), |it| it.owner.into()),
            project: facts.and_then(|it| it.project).map(Into::into),
            person: facts.and_then(|it| it.person),
            newcomer: new_in_sales(),
            due: facts.and_then(|it| it.due).map(deal_due),
            spot: Spot::default(),
            day_focus: cx.focus_handle().tab_stop(true),
            calendar: None,
            workspace,
            remote,
            id,
            known,
            client,
            title,
            value,
            contact,
            lack: None,
            problem: None,
            asking: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.client.update(cx, |it, cx| it.focus(window, cx));
    }

    fn facts(&self, cx: &App) -> Result<DealFacts, Lack> {
        let line = |field: &Entity<InputState>, lack| {
            let words = limits::clean_title(&field.read(cx).value());
            if words.is_empty() {
                Err(lack)
            } else {
                Ok(words)
            }
        };
        let value = Amount::parse(&self.value.read(cx).value(), decimal_mark());
        let value = value.and_then(Amount::as_whole);
        let value = value.filter(|it| (0..=limits::DEAL_VALUE).contains(it));
        let contact = limits::clean_title(&self.contact.read(cx).value());
        let has_contacts = self.has_contacts(cx);
        Ok(DealFacts {
            client: line(&self.client, Lack::Client)?,
            title: line(&self.title, Lack::Title)?,
            value: value.ok_or(Lack::Value)?,
            stage: self.stage,
            // Everybody in a workspace on a server has an ID of it.
            owner: self.owner.on_wire().ok_or(Lack::Client)?,
            // What an older application wrote there is a contact from now on.
            contact: if has_contacts { String::new() } else { contact },
            project: self.project.and_then(ProjectId::on_wire),
            person: self.person,
            due: self.due.and_then(deal_due_on_wire),
        })
    }

    fn has_contacts(&self, cx: &App) -> bool {
        self.workspace.read(cx).offers(Capability::SalesContacts)
    }

    fn contacts<'a>(&self, cx: &'a App) -> &'a [SalesContact] {
        let told = self.remote.read(cx).sales_contacts(self.of);
        told.unwrap_or_default()
    }

    /// Who was typed, if nobody was chosen: somebody known at that client, or
    /// somebody new.
    fn typed_person(&self, client: &str, cx: &App) -> Option<(ContactId, Option<ContactFacts>)> {
        let name = limits::clean_title(&self.contact.read(cx).value());
        if self.person.is_some() || name.is_empty() || !self.has_contacts(cx) {
            return None;
        }
        let known = self
            .contacts(cx)
            .iter()
            .find(|it| is_same(&it.facts.name, &name) && is_same(&it.facts.client, client));
        if let Some(known) = known {
            return Some((known.id, None));
        }
        let facts = ContactFacts {
            name,
            client: client.to_owned(),
            ..ContactFacts::default()
        };
        Some((self.newcomer, Some(facts)))
    }

    /// The dialog closes once the server has it.
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            return;
        }
        self.problem = None;
        cx.notify();
        let mut to = match self.facts(cx) {
            Ok(to) => to,
            Err(lack) => {
                self.lack = Some(lack);
                let field = match lack {
                    Lack::Client => &self.client,
                    Lack::Title => &self.title,
                    Lack::Value => &self.value,
                };
                field.update(cx, |it, cx| it.focus(window, cx));
                return;
            }
        };
        let (of, id, from) = (self.of, self.id, self.known.clone());
        let mut newcomer = None;
        if let Some((person, facts)) = self.typed_person(&to.client, cx) {
            to.person = Some(person);
            newcomer = facts.map(|facts| (person, facts));
        }
        let asked = self.remote.update(cx, |remote, cx| {
            remote.save_deal_and_contact(of, id, to, from, newcomer, cx)
        });
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let failure = asked.await.err();
            // An error means that the dialog closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.asking = None;
                this.problem = failure.map(change_words);
                if failure.is_some() {
                    // Whoever opens the form again begins with what is so now.
                    this.remote.update(cx, Remote::ask_sales).detach();
                }
                cx.notify();
                if failure.is_none() {
                    window.close_dialog(cx);
                }
            });
        }));
    }

    fn complaint(&self, about: Lack, words: &str, cx: &App) -> Option<impl IntoElement + use<>> {
        let is_it = self.lack == Some(about);
        is_it.then(|| problem_line("deal-lack", text(words), cx))
    }

    fn render_stage(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (current, form) = (self.stage, cx.weak_entity());
        let value = stage_label(current);
        choice("deal-form-stage", "sales.stage", value, cx).dropdown_menu(move |menu, _, _| {
            let form = form.clone();
            choose(menu, &stages(), current, move |stage, _, cx| {
                // An error means that the dialog closed.
                _ = form.update(cx, |form, cx| {
                    form.stage = stage;
                    cx.notify();
                });
            })
        })
    }

    fn render_owner(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let sales = self.remote.read(cx).sales(self.of);
        let choices: Choices<MemberId> = sales.map_or_default(|it| owners(data, it));
        let value = data.member(self.owner);
        let value = value.map_or_default(|it| SharedString::from(&it.name));
        let (current, form) = (self.owner, cx.weak_entity());
        choice("deal-form-owner", "sales.owner", value, cx).dropdown_menu(move |menu, _, _| {
            let form = form.clone();
            choose(menu, &choices, current, move |owner, _, cx| {
                // An error means that the dialog closed.
                _ = form.update(cx, |form, cx| {
                    form.owner = owner;
                    cx.notify();
                });
            })
        })
    }

    fn render_project(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let (current, form) = (self.project, cx.weak_entity());
        let choices = projects(data, current);
        let value = project_label(data, current);
        choice("deal-form-project", "sales.project", value, cx).dropdown_menu(move |menu, _, _| {
            let form = form.clone();
            choose(menu, &choices, current, move |project, _, cx| {
                // An error means that the dialog closed.
                _ = form.update(cx, |form, cx| {
                    form.project = project;
                    cx.notify();
                });
            })
        })
    }

    /// Whoever fits what was typed, or works for the client if nothing was.
    fn render_suggestions(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let typed = limits::clean_title(&self.contact.read(cx).value()).to_lowercase();
        let client = limits::clean_title(&self.client.read(cx).value());
        let fits = |it: &&SalesContact| {
            let ContactFacts {
                name, client: at, ..
            } = &it.facts;
            if typed.is_empty() {
                !client.is_empty() && is_same(at, &client)
            } else {
                format!("{name} {at}").to_lowercase().contains(&typed)
            }
        };
        let contacts = self.contacts(cx);
        // One that was deleted is as good as none.
        let is_chosen = contacts.iter().any(|it| Some(it.id) == self.person);
        let found = contacts.iter().filter(|_| !is_chosen).filter(fits);
        let found = found.take(SUGGESTIONS).map(|it| {
            let (id, name) = (it.id, SharedString::from(&it.facts.name));
            let label = [&*it.facts.name, &*it.facts.client];
            let label = label.into_iter().filter(|it| !it.is_empty());
            let label = label.collect::<Vec<_>>().join(" · ");
            Button::new(("pick-contact", id.get()))
                .outline()
                .small()
                .max_w_full()
                .border_color(cx.theme().border)
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.person = Some(id);
                    this.contact.update(cx, |field, cx| {
                        field.set_value(name.clone(), window, cx);
                        field.focus(window, cx);
                    });
                    cx.notify();
                }))
        });
        let found: Vec<_> = found.collect();
        let newcomer = self.typed_person(&client, cx);
        let newcomer = newcomer.and_then(|it| it.1).map(|facts| {
            let words = text_with("sales.contact_new", "name", &facts.name);
            div()
                .id("deal-newcomer")
                .test_support()
                .role(Role::Status)
                .aria_label(words.clone())
                .type_meta()
                .text_color(cx.theme().muted_foreground)
                .child(words)
        });
        v_flex()
            .gap_1p5()
            .when(!found.is_empty(), |all| {
                all.child(
                    h_flex()
                        .id("deal-contacts")
                        .role(Role::Group)
                        .aria_label(text("sales.contacts"))
                        .flex_wrap()
                        .gap_2()
                        .children(found),
                )
            })
            .children(newcomer)
    }

    fn open_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = self.spot.get() else {
            return;
        };
        let dates = Dates {
            start: None,
            due: self.due.map(Due::on),
        };
        let form = cx.weak_entity();
        self.calendar = Some(Calendar::open(
            button.bottom_left() + point(px(0.), px(4.)),
            (self.workspace.read(cx).now(), dates, DateField::Day),
            self.day_focus.clone(),
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |dates, _, cx| {
                // An error means that the dialog closed.
                _ = form.update(cx, |form, cx| {
                    form.due = dates.due.map(Due::day);
                    cx.notify();
                });
            },
        ));
        cx.notify();
    }

    fn render_due(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let value = match self.due {
            Some(day) => full_date_label(Moment::new(day, 12, 0)),
            None => text("sales.no_due"),
        };
        let button = choice("deal-form-due", "sales.due", value, cx)
            .track_focus(&self.day_focus)
            .on_click(cx.listener(|this, _, window, cx| this.open_calendar(window, cx)));
        h_flex()
            .relative()
            .child(note_bounds(&self.spot))
            .child(button)
    }

    fn render_contact(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let contact = self.contact.read(cx).value();
        let has_contacts = self.has_contacts(cx);
        let suggestions = has_contacts.then(|| self.render_suggestions(cx));
        v_flex()
            // Tells its note about the length from the others.
            .id("deal-form-contact")
            .gap_1p5()
            .child(
                Input::new(&self.contact)
                    .large()
                    .aria_label(text("sales.contact")),
            )
            .children(full_note(&contact, limits::DEAL_CONTACT, cx))
            .children(suggestions)
    }
}

fn is_same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// What the field for the contact begins with.
fn contact_words(
    known: Option<&DealFacts>,
    workspace: &Entity<Workspace>,
    remote: &Entity<Remote>,
    cx: &App,
) -> String {
    let of = workspace.read(cx).id();
    let person = known.and_then(|it| it.person);
    let contacts = remote.read(cx).sales_contacts(of);
    let mut contacts = contacts.unwrap_or_default().iter();
    let person = contacts.find(|it| Some(it.id) == person);
    match person {
        Some(person) => person.facts.name.clone(),
        None => known.map_or_default(|it| it.contact.clone()),
    }
}

/// What was wrong may be right once somebody types.
fn heed(field: &Entity<InputState>, about: Lack, cx: &mut Context<DealForm>) -> Subscription {
    cx.subscribe(field, move |this, _, event, cx| {
        if matches!(event, InputEvent::Change) {
            this.lack.take_if(|it| *it == about);
            cx.notify();
        }
    })
}

/// A button that shows what is chosen.
fn choice(id: &'static str, label: &str, value: SharedString, cx: &App) -> Button {
    let muted = cx.theme().muted_foreground;
    Button::new(id)
        .ghost()
        .accessibility_label(format!("{}: {value}", text(label)))
        .child(
            h_flex()
                .gap_2()
                .child(value)
                .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
        )
}

fn line<V: IntoElement>(label: &str, value: V, cx: &App) -> impl IntoElement + use<V> {
    h_flex()
        .min_h(rems(2.75))
        .gap_3()
        .type_row()
        .child(
            div()
                .flex_none()
                .w(rems(9.))
                .text_color(cx.theme().muted_foreground)
                .child(text(label)),
        )
        .child(value)
}

impl Render for DealForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let client = self.client.read(cx).value();
        let title = self.title.read(cx).value();
        let problem = self.problem.clone();
        // An older server would forget them.
        let has_details = self.workspace.read(cx).offers(Capability::DealDetails);
        let contact = has_details.then(|| self.render_contact(cx));
        let project = has_details.then(|| self.render_project(cx));
        let project = project.map(|it| line("sales.project", it, cx));
        let due = self.has_contacts(cx).then(|| self.render_due(cx));
        let due = due.map(|it| line("sales.due", it, cx));
        v_flex()
            .id("deal-form")
            .pt_2()
            .gap_4()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Input::new(&self.client)
                            .large()
                            .aria_label(text("sales.client")),
                    )
                    .children(self.complaint(Lack::Client, "sales.client_missing", cx))
                    .children(full_note(&client, limits::DEAL_CLIENT, cx)),
            )
            .child(
                v_flex()
                    // Tells its note about the length from that of the client.
                    .id("deal-form-work")
                    .gap_1p5()
                    .child(
                        Input::new(&self.title)
                            .large()
                            .aria_label(text("sales.work")),
                    )
                    .children(self.complaint(Lack::Title, "sales.work_missing", cx))
                    .children(full_note(&title, limits::DEAL_TITLE, cx)),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Input::new(&self.value)
                            .large()
                            .aria_label(text("sales.value"))
                            .prefix(div().type_row().text_color(muted).child("Rp")),
                    )
                    .children(self.complaint(Lack::Value, "sales.value_wrong", cx)),
            )
            .children(contact)
            .child(
                v_flex()
                    .child(line("sales.stage", self.render_stage(cx), cx))
                    .child(line("sales.owner", self.render_owner(cx), cx))
                    .children(due)
                    .children(project),
            )
            .children(problem.map(|words| problem_line("deal-problem", words, cx)))
            .children(self.calendar.as_ref().map(Floating::render))
    }
}
