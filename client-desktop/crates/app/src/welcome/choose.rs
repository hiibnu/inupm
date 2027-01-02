//! Where to go when an address has workspaces or invitations.

use gpui_kit::{
    AnyElement, App, Context, Div, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Found, Invitation, InviteId, WorkspaceId, WorkspaceInfo};
use inupm_ui::{TypeScale, text, text_count, text_with, text_with_all};

use super::{card, complaint, heading, initial, ways};
use crate::{
    members::access_label,
    pages::{
        CHOICE_CONTEXT, CHOICES_CONTEXT, DeleteEntry, OpenEntry, SelectNext, SelectPrevious,
        neighbour,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Open(WorkspaceId),
    Join(InviteId),
    Create,
    /// Someone got a link. Only a server knows any.
    Link,
}

pub enum ChooseEvent {
    Chosen(Choice),
    Back,
}

pub struct Choose {
    email: SharedString,
    found: Found,
    /// Turned down here. That counts only once someone is in.
    declined: Vec<InviteId>,
    selected: Choice,
    has_links: bool,
    /// The one that is being opened.
    waiting: Option<Choice>,
    problem: Option<SharedString>,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl EventEmitter<ChooseEvent> for Choose {}

impl Focusable for Choose {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Who invited, and as what.
pub fn invited_words(invitation: &Invitation) -> SharedString {
    let role = access_label(invitation.access);
    let mut values = vec![("name", &*invitation.by), ("role", &*role)];
    match &invitation.channel {
        Some(channel) => {
            values.push(("channel", channel));
            text_with_all("welcome.invited_to", &values)
        }
        None => text_with_all("welcome.invited", &values),
    }
}

impl Choose {
    /// Nothing else changes while this covers everything, so what was found
    /// stays as it is.
    pub fn new(email: &str, found: Found, has_links: bool, cx: &mut Context<Self>) -> Self {
        let selected = choices(&found, has_links);
        let selected = selected.into_iter().next().unwrap_or(Choice::Create);
        Self {
            email: email.to_owned().into(),
            found,
            declined: Vec::new(),
            selected,
            has_links,
            waiting: None,
            problem: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        }
    }

    pub fn found(&self) -> &Found {
        &self.found
    }

    pub fn declined(&self) -> &[InviteId] {
        &self.declined
    }

    pub fn set_waiting(&mut self, waiting: Option<Choice>, cx: &mut Context<Self>) {
        self.waiting = waiting;
        if waiting.is_some() {
            self.problem = None;
        }
        cx.notify();
    }

    pub fn fail(&mut self, words: Option<SharedString>, cx: &mut Context<Self>) {
        self.waiting = None;
        self.problem = words;
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let all = choices(&self.found, self.has_links);
        if let Some(next) = neighbour(&all, Some(self.selected), forward) {
            self.selected = next;
            if let Some(ix) = all.iter().position(|it| *it == next) {
                self.scroll.scroll_to_item(ix);
            }
            cx.notify();
        }
    }

    fn take(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if self.waiting.is_some() {
            return;
        }
        self.selected = choice;
        cx.notify();
        match choice {
            Choice::Join(id) if self.declined.contains(&id) => self.set_declined(id, false, cx),
            _ => cx.emit(ChooseEvent::Chosen(choice)),
        }
    }

    fn set_declined(&mut self, id: InviteId, is_declined: bool, cx: &mut Context<Self>) {
        if self.waiting.is_some() {
            return;
        }
        self.declined.retain(|it| *it != id);
        if is_declined {
            self.declined.push(id);
        }
        self.selected = Choice::Join(id);
        cx.notify();
    }

    fn row(
        &self,
        choice: Choice,
        label: String,
        cx: &Context<Self>,
    ) -> impl StatefulInteractiveElement + Styled + ParentElement + IntoElement + use<> {
        let is_selected = self.selected == choice;
        let theme = cx.theme();
        let hover = theme.list_hover;
        let id = match choice {
            Choice::Open(id) => ("open-workspace", id.0),
            Choice::Join(id) => ("invitation", id.0),
            Choice::Create => ("create-workspace", 0),
            Choice::Link => ("paste-link", 0),
        };
        h_flex()
            .id(id)
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(is_selected)
            .flex_none()
            .w_full()
            .p_3()
            .gap_3()
            .rounded(rems(0.75))
            .map(|row| {
                if is_selected {
                    row.bg(theme.list_active).aria_active_descendant()
                } else {
                    row.hover(|style| style.bg(hover))
                }
            })
    }

    fn render_own(&self, own: &WorkspaceInfo, cx: &Context<Self>) -> AnyElement {
        let people = text_count("nav.one_member", "nav.members", own.people as u64);
        let below = format!("{people} · {}", access_label(own.access));
        let choice = Choice::Open(own.id);
        self.row(choice, format!("{}, {below}", own.name), cx)
            .on_click(cx.listener(move |this, _, _, cx| this.take(choice, cx)))
            .child(initial(&own.name, 2.625, cx).type_heading())
            .child(lines((&own.name).into(), below.into(), cx))
            .child(self.render_end(choice, cx))
            .into_any_element()
    }

    fn render_invitation(&self, invitation: &Invitation, cx: &Context<Self>) -> AnyElement {
        let id = invitation.id;
        let choice = Choice::Join(id);
        let is_declined = self.declined.contains(&id);
        let below = if is_declined {
            text("welcome.declined")
        } else {
            invited_words(invitation)
        };
        let name = &invitation.workspace;
        let answers = h_flex().key_context(CHOICE_CONTEXT).pt_2().gap_2();
        let answers = if is_declined {
            answers.child(
                Button::new(("undo-decline", id.0))
                    .outline()
                    .label(text("welcome.undo"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_declined(id, false, cx);
                        this.focus.focus(window, cx);
                    })),
            )
        } else {
            let label = |key: &str| text_with(key, "name", name);
            answers
                .child(
                    Button::new(("join", id.0))
                        .outline()
                        .loading(self.waiting == Some(choice))
                        .label(text("welcome.join"))
                        .accessibility_label(label("welcome.join_title"))
                        .on_click(cx.listener(move |this, _, _, cx| this.take(choice, cx))),
                )
                .child(
                    Button::new(("decline", id.0))
                        .ghost()
                        .label(text("welcome.decline"))
                        .accessibility_label(label("welcome.decline_from"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_declined(id, true, cx);
                            this.focus.focus(window, cx);
                        })),
                )
        };
        self.row(choice, format!("{name}, {below}"), cx)
            .items_start()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = choice;
                this.focus.focus(window, cx);
                cx.notify();
            }))
            .child(
                initial(name, 2.625, cx)
                    .type_heading()
                    .when(is_declined, |tile| tile.opacity(0.5)),
            )
            .child(lines(name.into(), below, cx).child(answers))
            .into_any_element()
    }

    /// Where a row leads on, or that it does just now.
    fn render_end(&self, choice: Choice, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        if self.waiting == Some(choice) {
            return Spinner::new().small().color(muted).into_any_element();
        }
        let icon = Icon::new(IconName::ChevronRight).small();
        icon.text_color(muted).into_any_element()
    }

    /// What nobody found under the address.
    fn render_other(&self, choice: Choice, cx: &Context<Self>) -> AnyElement {
        let (icon, words) = match choice {
            Choice::Link => (
                Icon::new(AppIcon::Link2),
                ["welcome.link", "welcome.link_about"],
            ),
            _ => (
                Icon::new(IconName::Plus),
                ["welcome.new", "welcome.new_hint"],
            ),
        };
        let [title, hint] = words.map(text);
        let theme = cx.theme();
        self.row(choice, format!("{title}, {hint}"), cx)
            .on_click(cx.listener(move |this, _, _, cx| this.take(choice, cx)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(rems(2.625))
                    .rounded(rems(0.8125))
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .child(icon),
            )
            .child(lines(title, hint, cx))
            .child(self.render_end(choice, cx))
            .into_any_element()
    }
}

fn choices(found: &Found, has_links: bool) -> Vec<Choice> {
    let own = found.workspaces.iter().map(|it| Choice::Open(it.id));
    let invitations = found.invitations.iter().map(|it| Choice::Join(it.id));
    let link = has_links.then_some(Choice::Link);
    let create = (!found.is_closed).then_some(Choice::Create);
    let all = own.chain(invitations).chain(create).chain(link);
    all.collect()
}

/// A name, and what is worth knowing about it. A long sentence wraps.
fn lines(title: SharedString, below: SharedString, cx: &App) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(
            div()
                .truncate()
                .type_row()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .type_meta()
                .text_color(cx.theme().muted_foreground)
                .child(below),
        )
}

impl Render for Choose {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let own = self.found.workspaces.iter();
        let own: Vec<_> = own.map(|it| self.render_own(it, cx)).collect();
        let invitations = self.found.invitations.iter();
        let invitations: Vec<_> = invitations
            .map(|it| self.render_invitation(it, cx))
            .collect();
        let list = div()
            .id("sign-in-choices")
            .test_support()
            .key_context(CHOICES_CONTEXT)
            .track_focus(&self.focus)
            .role(Role::ListBox)
            .aria_label(text("welcome.choices"))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &OpenEntry, _, cx| this.take(this.selected, cx)))
            .on_action(cx.listener(|this, _: &DeleteEntry, _, cx| {
                if let Choice::Join(id) = this.selected {
                    this.set_declined(id, true, cx);
                }
            }))
            .min_h_0()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(own)
            .children(invitations)
            .children((!self.found.is_closed).then(|| self.render_other(Choice::Create, cx)))
            .children(self.has_links.then(|| self.render_other(Choice::Link, cx)));
        // The kit scrolls to what Tab reaches only next to its scrollbar.
        let list = v_flex()
            .relative()
            // The fill of a row lines up with the text above.
            .mx(rems(-0.75))
            // Cuts through a row, so that it shows when there are more.
            .max_h(rems(20.))
            .child(list)
            .vertical_scrollbar(&self.scroll);
        let back = Button::new("back-to-code")
            .ghost()
            .large()
            .label(text("welcome.back"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChooseEvent::Back)));
        // Whoever has nothing yet has nothing to choose from.
        let is_new = self.found.workspaces.is_empty() && self.found.invitations.is_empty();
        let title = if is_new && self.has_links {
            "welcome.begin_title"
        } else {
            "welcome.choose_title"
        };
        card(cx)
            .child(heading(
                text(title),
                text_with("welcome.choose_hint", "email", &self.email),
                cx,
            ))
            .children((is_new && self.found.is_closed).then(|| {
                let words = text("welcome.closed");
                div()
                    .id("welcome-closed")
                    .test_support()
                    .role(Role::Note)
                    .aria_label(words.clone())
                    .type_meta()
                    .text_color(cx.theme().muted_foreground)
                    .child(words)
            }))
            .child(list)
            .children(self.problem.clone().map(|words| complaint(words, cx)))
            .child(ways(Some(back.into_any_element()), None))
    }
}
