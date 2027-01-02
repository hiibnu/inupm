//! The contacts of the company, as a part of the page with the deals, which asks
//! the server for both.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, TestSupportExt, Window,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Query, Workspace, WorkspaceId};
use inupm_protocol::{ContactFacts, ContactId, SalesContact};
use inupm_ui::{
    TypeScale, copy_words, notice, soft_input, text, text_count, text_with, undo_button,
};

use super::{change_words, complain, contact_form::ContactForm, is_doubtful};
use crate::{
    remote::{Failure, Remote},
    shell::Form,
};

/// Rows before a button shows more.
const ROWS: usize = 100;

/// Identify the notifications of this part.
struct Deleted;
struct Copied;

pub struct ContactsView {
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    focus: FocusHandle,
    /// Only contacts with these words are listed.
    search: Entity<InputState>,
    most: usize,
    /// What the server is asked to change just now. Mostly one, but an undo
    /// does not wait for it.
    busy: Vec<(u64, Task<()>)>,
    /// The number of the last change.
    turn: u64,
    _subscriptions: [Subscription; 3],
}

impl ContactsView {
    pub fn new(
        workspace: Entity<Workspace>,
        remote: Entity<Remote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hint = text("sales.search_contacts");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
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
        Self {
            workspace,
            remote,
            focus: cx.focus_handle(),
            search,
            most: ROWS,
            busy: Vec::new(),
            turn: 0,
            _subscriptions: subscriptions,
        }
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| {
            search.set_placeholder(text("sales.search_contacts"), window, cx);
        });
        cx.notify();
    }

    fn contacts<'a>(&self, cx: &'a App) -> Option<&'a [SalesContact]> {
        let data = self.workspace.read(cx);
        self.remote.read(cx).sales_contacts(data.id())
    }

    fn contact(&self, id: ContactId, cx: &App) -> Option<SalesContact> {
        let mut contacts = self.contacts(cx)?.iter();
        contacts.find(|it| it.id == id).cloned()
    }

    /// Waits for a change. `then` also hears why it did not work.
    fn wait(
        &mut self,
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
                if failure.is_some() {
                    this.remote.update(cx, Remote::ask_sales).detach();
                }
                cx.notify();
                then(failure, window, cx);
            });
        });
        self.busy.push((turn, asking));
        cx.notify();
    }

    fn delete(&mut self, id: ContactId, window: &mut Window, cx: &mut Context<Self>) {
        let contact = self.contact(id, cx).filter(|_| self.busy.is_empty());
        let Some(SalesContact { facts, .. }) = contact else {
            return;
        };
        self.focus.focus(window, cx);
        let of = self.workspace.read(cx).id();
        let asked = self.remote.update(cx, |remote, cx| {
            remote.delete_contact(of, id, facts.clone(), cx)
        });
        let then = move |failure, window: &mut Window, cx: &mut Context<Self>| {
            let words = match failure {
                None => text_with("sales.deleted", "name", &facts.name),
                Some(failure) if is_doubtful(failure) => change_words(failure),
                Some(failure) => return complain(failure, window, cx),
            };
            offer_undo(words, (of, id), facts, window, cx);
        };
        self.wait(asked, then, window, cx);
    }

    fn restore(
        &mut self,
        (of, id): (WorkspaceId, ContactId),
        facts: ContactFacts,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let asked = self.remote.update(cx, |remote, cx| {
            remote.save_contact(of, id, facts.clone(), None, cx)
        });
        let then = move |failure, window: &mut Window, cx: &mut Context<Self>| match failure {
            None => {}
            // Nothing else here knows what the contact was.
            Some(failure) if is_doubtful(failure) => {
                offer_undo(change_words(failure), (of, id), facts, window, cx);
            }
            Some(failure) => complain(failure, window, cx),
        };
        self.wait(asked, then, window, cx);
    }

    pub fn open_form(
        &self,
        known: Option<SalesContact>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, confirm) = if known.is_some() {
            ("sales.edit_contact", "sales.save")
        } else {
            ("sales.new_contact", "sales.add_contact")
        };
        let (of, remote) = (self.workspace.read(cx).id(), self.remote.clone());
        let form = cx.new(|cx| ContactForm::new(of, remote, known, window, cx));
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

    // Drawing

    fn render_search(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let icon = Icon::new(IconName::Search)
            .small()
            .text_color(cx.theme().muted_foreground);
        h_flex().px_3().pb_2().child(
            div()
                .id("contacts-search")
                .test_support()
                .w(rems(24.))
                .max_w_full()
                .child(
                    soft_input(&self.search, cx)
                        .large()
                        .cleanable(true)
                        .aria_label(text("sales.search_contacts"))
                        .prefix(icon),
                ),
        )
    }

    fn render_contact(&self, contact: &SalesContact, cx: &Context<Self>) -> AnyElement {
        let (id, facts) = (contact.id, &contact.facts);
        let sales = self.remote.read(cx).sales(self.workspace.read(cx).id());
        let deals = sales.map_or(0, |it| {
            let theirs = it.deals.iter().filter(|it| it.facts.person == Some(id));
            u64::try_from(theirs.count()).unwrap_or(u64::MAX)
        });
        let name = SharedString::from(&facts.name);
        let below = [&facts.client, &facts.job, &facts.phone, &facts.email];
        let below: Vec<&str> = below
            .into_iter()
            .map(String::as_str)
            .filter(|it| !it.is_empty())
            .collect();
        let below = below.join(" · ");
        let deals = (deals > 0).then(|| text_count("sales.one_deal", "sales.deals", deals));
        let parts = [&*name, &*below, deals.as_deref().unwrap_or_default()];
        let parts: Vec<_> = parts.into_iter().filter(|it| !it.is_empty()).collect();
        let muted = cx.theme().muted_foreground;
        h_flex()
            .id(("contact", id.get()))
            .test_support()
            .role(Role::ListItem)
            .aria_label(parts.join(", "))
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
                            .child(name.clone()),
                    )
                    .when(!below.is_empty(), |words| {
                        words.child(
                            div()
                                .type_meta()
                                .tabular()
                                .truncate()
                                .text_color(muted)
                                .child(below),
                        )
                    }),
            )
            .children(deals.map(|deals| {
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .child(deals)
            }))
            .child(self.render_menu(contact, &name, cx))
            .into_any_element()
    }

    fn render_menu(
        &self,
        contact: &SalesContact,
        name: &SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, view) = (contact.id, cx.weak_entity());
        let has_phone = !contact.facts.phone.is_empty();
        let has_email = !contact.facts.email.is_empty();
        let label = text_with("channel.menu_of", "name", name);
        Button::new(("contact-menu", id.get()))
            .ghost()
            .size(rems(2.))
            .icon(IconName::Ellipsis)
            .disabled(!self.busy.is_empty())
            .accessibility_label(label.clone())
            .tooltip(label)
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &str,
                            then: fn(
                    &mut Self,
                    SalesContact,
                    &mut Window,
                    &mut Context<Self>,
                )| {
                    let view = view.clone();
                    PopupMenuItem::new(text(label)).on_click(move |_, window, cx| {
                        let view = view.clone();
                        // The menu first gives the keyboard back.
                        window.defer(cx, move |window, cx| {
                            // An error means that the page closed.
                            _ = view.update(cx, |this, cx| {
                                if let Some(contact) = this.contact(id, cx) {
                                    then(this, contact, window, cx);
                                }
                            });
                        });
                    })
                };
                menu.item(item("sales.edit_more", |this, contact, window, cx| {
                    this.open_form(Some(contact), window, cx);
                }))
                .when(has_phone, |menu| {
                    menu.item(item("sales.copy_phone", |_, contact, window, cx| {
                        copy(contact.facts.phone, "sales.phone_copied", window, cx);
                    }))
                })
                .when(has_email, |menu| {
                    menu.item(item("sales.copy_email", |_, contact, window, cx| {
                        copy(contact.facts.email, "sales.email_copied", window, cx);
                    }))
                })
                .separator()
                .item(item("sales.delete", |this, contact, window, cx| {
                    this.delete(contact.id, window, cx);
                }))
            })
    }
}

fn copy(words: String, done: &'static str, window: &mut Window, cx: &mut App) {
    copy_words(words, cx);
    let done = notice(move || text(done)).id::<Copied>();
    window.push_notification(done.autohide(true), cx);
}

/// Bringing back a contact that was never deleted does no harm.
fn offer_undo(
    words: SharedString,
    (of, id): (WorkspaceId, ContactId),
    facts: ContactFacts,
    window: &mut Window,
    cx: &mut Context<ContactsView>,
) {
    let page = cx.weak_entity();
    let undo = notice(move || words.clone())
        .id1::<Deleted>(("contact-deleted", id.get()))
        .action(undo_button("undo-contact", move |window, cx| {
            // An error means that the page closed.
            _ = page.update(cx, |page, cx| {
                page.restore((of, id), facts.clone(), window, cx);
            });
        }))
        .autohide(true);
    window.push_notification(undo, cx);
}

/// Looks at everything that the row of a contact says in words.
fn is_found(query: &Query, facts: &ContactFacts) -> bool {
    let ContactFacts {
        name,
        client,
        job,
        phone,
        email,
    } = facts;
    let all = format!("{name} {client} {job} {phone} {email}");
    query.score(&all).is_some()
}

impl Render for ContactsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let contacts = self.contacts(cx);
        let all = contacts.unwrap_or_default();
        let query = Query::new(&self.search.read(cx).value());
        let listed = all.iter();
        let listed = listed.filter(|it| query.is_blank() || is_found(&query, &it.facts));
        let listed: Vec<_> = listed.collect();
        let rows = listed.iter().take(self.most);
        let rows: Vec<_> = rows.map(|it| self.render_contact(it, cx)).collect();
        let none = (contacts.is_some() && listed.is_empty()).then(|| {
            let words = if all.is_empty() {
                "sales.no_contacts"
            } else {
                "sales.no_contact_found"
            };
            div()
                .id("no-contacts")
                .test_support()
                .role(Role::Note)
                .aria_label(text(words))
                .px_3()
                .type_row()
                .text_color(cx.theme().muted_foreground)
                .child(text(words))
        });
        let more = (listed.len() > self.most).then(|| {
            Button::new("more-contacts")
                .outline()
                .border_color(cx.theme().border)
                .label(text("sales.more"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.most += ROWS;
                    cx.notify();
                }))
        });
        let search = (!all.is_empty()).then(|| self.render_search(cx));
        v_flex()
            .id("contacts-part")
            .track_focus(&self.focus)
            .children(search)
            .children(none)
            .child(
                v_flex()
                    .id("contacts")
                    .role(Role::List)
                    .aria_label(text("sales.contacts"))
                    .children(rows),
            )
            .children(more.map(|more| h_flex().px_3().pt_2().child(more)))
    }
}
