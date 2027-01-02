//! The form that writes a contact down, or changes it.

use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Task, Window,
    component::{
        Sizable, WindowExt,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
};
use inupm_domain::WorkspaceId;
use inupm_protocol::{ContactFacts, ContactId, SalesContact, limits};
use inupm_ui::text;

use super::{change_words, problem_line};
use crate::{
    goals::{end_at, full_note},
    remote::{Remote, new_in_sales},
};

struct Field {
    id: &'static str,
    label: &'static str,
    most: usize,
    words: Entity<InputState>,
}

pub struct ContactForm {
    of: WorkspaceId,
    remote: Entity<Remote>,
    /// The same for every try, so that none makes a second contact.
    id: ContactId,
    /// What is changed, as it was when the form opened.
    known: Option<ContactFacts>,
    /// The name comes first, then what may be empty.
    name: Field,
    client: Field,
    job: Field,
    phone: Field,
    email: Field,
    is_nameless: bool,
    problem: Option<SharedString>,
    /// The server is asked. Dropping it drops the answer.
    pub asking: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl ContactForm {
    pub fn new(
        of: WorkspaceId,
        remote: Entity<Remote>,
        known: Option<SalesContact>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (id, known) = match known {
            Some(contact) => (contact.id, Some(contact.facts)),
            None => (new_in_sales(), None),
        };
        let facts = known.clone().unwrap_or_default();
        let mut field = |id, label, hint: &str, most, words: String| {
            let hint = text(hint);
            let words = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(words)
            });
            Field {
                id,
                label,
                most,
                words,
            }
        };
        let name = field(
            "contact-name",
            "sales.contact_name",
            "sales.contact_name_hint",
            limits::CONTACT_NAME,
            facts.name,
        );
        let client = field(
            "contact-client",
            "sales.client",
            "sales.contact_client_hint",
            limits::DEAL_CLIENT,
            facts.client,
        );
        let job = field(
            "contact-job",
            "sales.job",
            "sales.job_hint",
            limits::CONTACT_JOB,
            facts.job,
        );
        let phone = field(
            "contact-phone",
            "sales.phone",
            "sales.phone_hint",
            limits::CONTACT_PHONE,
            facts.phone,
        );
        let email = field(
            "contact-email",
            "sales.email",
            "sales.email_hint",
            limits::CONTACT_EMAIL,
            facts.email,
        );
        let all = [&name, &client, &job, &phone, &email].into_iter();
        let mut subscriptions: Vec<_> = all
            .map(|it| end_at(&it.words, it.most, window, cx))
            .collect();
        subscriptions.push(cx.subscribe(&name.words, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.is_nameless = false;
                cx.notify();
            }
        }));
        Self {
            of,
            remote,
            id,
            known,
            name,
            client,
            job,
            phone,
            email,
            is_nameless: false,
            problem: None,
            asking: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.words.update(cx, |it, cx| it.focus(window, cx));
    }

    /// The dialog closes once the server has it.
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            return;
        }
        self.problem = None;
        cx.notify();
        let line = |field: &Field| limits::clean_title(&field.words.read(cx).value());
        let to = ContactFacts {
            name: line(&self.name),
            client: line(&self.client),
            job: line(&self.job),
            phone: line(&self.phone),
            email: line(&self.email),
        };
        if to.name.is_empty() {
            self.is_nameless = true;
            return self.focus(window, cx);
        }
        let (of, id, from) = (self.of, self.id, self.known.clone());
        let asked = self
            .remote
            .update(cx, |remote, cx| remote.save_contact(of, id, to, from, cx));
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
}

impl Render for ContactForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let all = [
            &self.name,
            &self.client,
            &self.job,
            &self.phone,
            &self.email,
        ];
        let fields = all.map(|field| {
            let words = field.words.read(cx).value();
            let is_missing = self.is_nameless && field.id == self.name.id;
            let missing = is_missing
                .then(|| problem_line("contact-lack", text("sales.contact_name_missing"), cx));
            v_flex()
                // Tells its note about the length from the others.
                .id(field.id)
                .gap_1p5()
                .child(
                    Input::new(&field.words)
                        .large()
                        .aria_label(text(field.label)),
                )
                .children(missing)
                .children(full_note(&words, field.most, cx))
        });
        let problem = self.problem.clone();
        v_flex()
            .id("contact-form")
            .pt_2()
            .gap_4()
            .children(fields)
            .children(problem.map(|words| problem_line("contact-problem", words, cx)))
    }
}
