use std::{cell::Cell, rc::Rc, time::Duration};

use gpui_kit::{
    Action, Anchor, App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, Render,
    ScrollHandle, SharedString, Styled, Subscription, Task, TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    canvas,
    component::{
        ActiveTheme, Disableable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Textarea, TextareaState},
        menu::{DropdownMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    Attachment, ConversationId, Draft, DraftPlace, FileId, FilePlace, Moment, ProjectId, TalkPlace,
    Workspace, markup,
};
use inupm_ui::{COMMAND_KEY, Elevation, Preferences, TypeScale, text, text_with};

use crate::{
    AttachFiles, Bold, BulletedList, CancelEdit, CloseSuggestions, Code, DropQuestion, EditLast,
    Italic, MentionPerson, NextPerson, NumberedList, PreviousPerson, Strikethrough,
    format::{self, Format},
    slash::SlashCommand,
};

mod attachments;
mod offers;
mod others;
mod sending;

use offers::{Dismissed, Suggestions};
use sending::{OpenEmoji, Question, When};

const MAX_ROWS: usize = 8;
/// How long someone stops typing before the draft is announced.
const REST: Duration = Duration::from_secs(1);

#[derive(Clone, Debug)]
pub enum ComposerEvent {
    /// With the files that stood in the draft.
    Submitted(SharedString, Vec<Attachment>),
    /// Show a picture that was not sent yet.
    ShowPicture(FilePlace, FileId),
    /// Send what stands in the draft at this time, or at one to be chosen.
    Later(Option<Moment>),
    /// Do what the command at the start of the draft asks for.
    Run(SlashCommand),
    /// Leave the message as it was.
    Cancelled,
    /// Change the last message instead of writing a new one.
    EditLast,
    /// A key changed the words of a new message, and there still are some.
    Writing(TalkPlace),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Message,
    /// In a narrow place, where only part of the hint fits.
    Reply,
    /// Stands in the timeline in place of the message it changes.
    Edit {
        is_narrow: bool,
    },
    /// Changes a longer text. It may end up empty, and Enter always starts a
    /// new line.
    Describe,
}

/// Where the text waits until it is sent.
struct Kept {
    place: DraftPlace,
    /// What both sides agreed on last. If the draft differs from it, someone
    /// changed the draft elsewhere.
    known: SharedString,
    _subscription: Subscription,
    /// The versions of other words for this place.
    others: Vec<u64>,
}

/// A growing text field. Whether Enter sends is a preference.
pub struct Composer {
    input: Entity<TextareaState>,
    placeholder: SharedString,
    /// The text of the message being changed.
    original: SharedString,
    workspace: Entity<Workspace>,
    /// Whether nobody else sees what is written here.
    is_private: bool,
    /// The project whose people read it.
    project: Option<ProjectId>,
    /// The conversation it writes in, whose groups can be called.
    chat: Option<ConversationId>,
    suggestions: Option<Suggestions>,
    dismissed: Option<Dismissed>,
    names_scroll: ScrollHandle,
    /// Where the field is, for the names above it.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    purpose: Purpose,
    /// Whether a change may leave no text behind.
    is_optional: bool,
    kept: Option<Kept>,
    /// Announces the draft after a rest.
    rest: Option<Task<()>>,
    is_composing: bool,
    emoji: Option<OpenEmoji>,
    question: Option<Question>,
    /// A command that does not exist, until the text changes.
    unknown: Option<SharedString>,
    /// Why some files are not among the others.
    problems: Vec<SharedString>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, MAX_ROWS)
                .submit_on_enter(Preferences::get(cx).enter_sends)
        });
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            // Cmd+Enter always sends, plain Enter only for those who want it.
            InputEvent::PressEnter { secondary, shift } => {
                if *secondary || (!shift && this.enter_sends(cx)) {
                    this.submit(When::Now, window, cx);
                }
            }
            InputEvent::Change => {
                this.question = None;
                this.unknown = None;
                if let Some(place) = this.keep(cx) {
                    cx.emit(ComposerEvent::Writing(place));
                }
                this.suggest(true, cx);
            }
            InputEvent::Blur => {
                this.leave(cx);
                this.suggestions = None;
                cx.notify();
            }
            // Someone may have gone on with the draft in another window.
            InputEvent::Focus => this.follow_draft(window, cx),
        });
        let caret = cx.observe(&input, |this, input, cx| {
            // The field tells of such words only when they are complete, and
            // until then others could be put in their place.
            let is_composing = input.read(cx).is_composing();
            if (std::mem::replace(&mut this.is_composing, is_composing) || is_composing)
                && let Some(place) = this.keep(cx)
            {
                cx.emit(ComposerEvent::Writing(place));
            }
            // The caret may have left the name.
            if this.suggestions.is_some() {
                this.suggest(false, cx);
            }
        });
        let preferences = cx.observe_global::<Preferences>(|this, cx| {
            let enter_sends = this.enter_sends(cx);
            this.input
                .update(cx, |input, cx| input.set_submit_on_enter(enter_sends, cx));
        });
        Self {
            input,
            placeholder: SharedString::default(),
            original: SharedString::default(),
            workspace,
            is_private: false,
            project: None,
            chat: None,
            suggestions: None,
            dismissed: None,
            names_scroll: ScrollHandle::new(),
            bounds: Rc::default(),
            purpose: Purpose::Message,
            is_optional: false,
            kept: None,
            rest: None,
            is_composing: false,
            emoji: None,
            question: None,
            unknown: None,
            problems: Vec::new(),
            _subscriptions: [events, caret, preferences],
        }
    }

    /// Shows the draft for a place, and from now on keeps it there.
    pub fn write_to(&mut self, place: DraftPlace, window: &mut Window, cx: &mut Context<Self>) {
        self.keep(cx);
        self.leave(cx);
        let known = draft_text(self.workspace.read(cx).draft(place));
        self.chat = match place {
            DraftPlace::Chat(chat) | DraftPlace::Thread(chat, _) => Some(chat),
            DraftPlace::Task(_) => None,
        };
        self.question = None;
        self.unknown = None;
        self.problems.clear();
        self.kept = Some(Kept {
            place,
            known: known.clone(),
            _subscription: cx.observe_in(&self.workspace.clone(), window, |this, _, window, cx| {
                this.follow_draft(window, cx);
                this.follow_others(cx);
            }),
            others: Vec::new(),
        });
        self.follow_others(cx);
        self.set_draft(known, window, cx);
    }

    /// Puts the words in the workspace. Tells where they are being written if
    /// they are new and not only blank.
    fn keep(&mut self, cx: &mut Context<Self>) -> Option<TalkPlace> {
        let draft = self.draft(cx);
        let kept = self.kept.as_mut()?;
        if kept.known == draft {
            return None;
        }
        let talk = match kept.place {
            DraftPlace::Chat(chat) => Some(TalkPlace::Chat(chat)),
            DraftPlace::Thread(chat, parent) => Some(TalkPlace::Thread(chat, parent)),
            DraftPlace::Task(_) => None,
        };
        let talk = talk.filter(|_| !draft.trim().is_empty());
        kept.known = draft.clone();
        let place = kept.place;
        self.workspace.update(cx, |workspace, cx| {
            // Every view follows the workspace, which is too much for a key.
            if workspace.set_draft(place, &draft) {
                cx.notify();
            }
        });
        // Otherwise nothing would save the rest of the words before the next
        // change of something else.
        let workspace = self.workspace.clone();
        self.rest = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(REST).await;
            workspace.update(cx, |_, cx| cx.notify());
        }));
        talk
    }

    /// The other devices may have the words now.
    fn leave(&self, cx: &mut Context<Self>) {
        let Some(kept) = &self.kept else {
            return;
        };
        self.workspace.update(cx, |workspace, cx| {
            if workspace.leave_draft(kept.place) {
                cx.notify();
            }
        });
    }

    /// Takes over a draft that was discarded or restored elsewhere, or that
    /// another device changed.
    fn follow_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kept) = &mut self.kept else {
            return;
        };
        let draft = draft_text(self.workspace.read(cx).draft(kept.place));
        let is_blank = draft.is_empty() && kept.known.trim().is_empty();
        if draft != kept.known && !is_blank {
            kept.known = draft.clone();
            self.show_draft(draft, window, cx);
        }
    }

    /// Shows other words and leaves the caret where it was, or after the last
    /// word if it was there.
    fn show_draft(&mut self, draft: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let (caret, end) = (input.cursor(), input.value().len());
        let caret = (caret < end).then(|| draft.floor_char_boundary(caret));
        self.set_draft(draft, window, cx);
        if let Some(caret) = caret {
            self.input.update(cx, |input, cx| {
                input.set_selected_range(caret..caret, cx);
            });
        }
    }

    pub fn compact(mut self) -> Self {
        self.purpose = Purpose::Reply;
        self
    }

    /// Starts with the text of an existing message.
    pub fn editing(
        mut self,
        body: SharedString,
        is_narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        self.purpose = Purpose::Edit { is_narrow };
        self.set_placeholder(text("chat.edit_label"), window, cx);
        self.rebase(body, window, cx);
        self
    }

    /// Accepts a change that leaves no text behind.
    pub fn optional(mut self, is_optional: bool) -> Self {
        self.is_optional = is_optional;
        self
    }

    /// Starts with a description, which may be empty.
    pub fn describing(
        mut self,
        body: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        self.purpose = Purpose::Describe;
        self.is_optional = true;
        self.input.update(cx, |input, cx| {
            input.set_auto_grow(3, 2 * MAX_ROWS, cx);
            input.set_submit_on_enter(false, cx);
        });
        self.rebase(body, window, cx);
        self
    }

    fn enter_sends(&self, cx: &App) -> bool {
        self.purpose != Purpose::Describe && Preferences::get(cx).enter_sends
    }

    /// Starts again from a newer text of the message.
    pub fn rebase(&mut self, body: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.original = body.clone();
        self.set_draft(body, window, cx);
    }

    /// Whether the text differs from the message it started with.
    pub fn is_changed(&self, cx: &App) -> bool {
        self.draft(cx).trim() != self.original.trim()
    }

    /// The handle of the text field.
    pub fn field_focus(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }

    /// The corner above the button that sends, in the window.
    pub fn corner(&self) -> Point<Pixels> {
        self.bounds.get().top_right()
    }

    /// Where the caret was drawn last, in the window.
    pub fn caret_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let input = self.input.read(cx);
        input.range_to_bounds(&(input.cursor()..input.cursor()))
    }

    pub fn draft(&self, cx: &App) -> SharedString {
        self.input.read(cx).value()
    }

    pub fn set_draft(&mut self, draft: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            // `set_value` leaves the caret at the start, `insert` after the text.
            input.set_value("", window, cx);
            if !draft.is_empty() {
                input.insert(draft, window, cx);
            }
        });
        self.forget_suggestions(cx);
        cx.notify();
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.placeholder == placeholder {
            return;
        }
        self.placeholder = placeholder.clone();
        self.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
        });
    }

    fn can_mention(&self, cx: &App) -> bool {
        !self.is_private && self.workspace.read(cx).members().len() > 1
    }

    /// The conversation of a text that is not kept as a draft.
    pub fn in_chat(mut self, chat: ConversationId) -> Self {
        self.chat = Some(chat);
        self
    }

    /// Nobody can be mentioned where nobody else sees it.
    pub fn set_private(&mut self, is_private: bool) {
        self.is_private = is_private;
    }

    pub fn is_private(&self) -> bool {
        self.is_private
    }

    /// Only whoever sees the project is offered to be mentioned.
    pub fn set_project(&mut self, project: Option<ProjectId>) {
        self.project = project;
    }

    pub fn project(&self) -> Option<ProjectId> {
        self.project
    }

    fn format(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            let change = format::apply(&input.value(), input.selected_range(), format);
            input.begin_undo_group();
            if input.value()[change.range.clone()] != change.text {
                input.set_selected_range(change.range, cx);
                input.replace(change.text, window, cx);
            }
            input.set_selected_range(change.selection, cx);
            input.end_undo_group();
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn is_edit(&self) -> bool {
        matches!(self.purpose, Purpose::Edit { .. } | Purpose::Describe)
    }

    fn edit_buttons(is_incomplete: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .flex_none()
            .gap_2()
            .child(
                Button::new("cancel-edit")
                    .ghost()
                    .label(text("chat.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::Cancelled))),
            )
            .child(
                Button::new("save-edit")
                    .primary()
                    .label(text("chat.save"))
                    .disabled(is_incomplete)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.submit(When::Now, window, cx)),
                    ),
            )
    }

    fn formats_button(&self, cx: &App) -> impl IntoElement + use<> {
        format_button(self.field_focus(cx))
    }
}

/// One button for all formats leaves the field calm. Each has a shortcut or can
/// be typed. They act on `field`.
pub fn format_button(field: FocusHandle) -> impl IntoElement {
    Button::new("format")
        .ghost()
        .icon(AppIcon::ALargeSmall)
        .size(rems(2.25))
        .accessibility_label(text("chat.format"))
        .tooltip(text("chat.format"))
        .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
            let item = |label: &str, icon: AppIcon, action: Box<dyn Action>| {
                PopupMenuItem::new(text(label)).icon(icon).action(action)
            };
            menu.action_context(field.clone())
                .item(item("format.bold", AppIcon::Bold, Box::new(Bold)))
                .item(item("format.italic", AppIcon::Italic, Box::new(Italic)))
                .item(item(
                    "format.struck",
                    AppIcon::Strikethrough,
                    Box::new(Strikethrough),
                ))
                .item(item("format.code", AppIcon::Code, Box::new(Code)))
                .separator()
                .item(item(
                    "format.bullets",
                    AppIcon::List,
                    Box::new(BulletedList),
                ))
                .item(item(
                    "format.numbers",
                    AppIcon::ListOrdered,
                    Box::new(NumberedList),
                ))
        })
}

fn draft_text(draft: Option<&Draft>) -> SharedString {
    draft.map_or_default(|draft| SharedString::from(&draft.text))
}

/// Whether a mark at this place ends a format.
fn closes_at(draft: &str, at: usize) -> bool {
    let line = draft[..at].rfind('\n').map_or(0, |ix| ix + 1);
    let end = draft[at..]
        .find('\n')
        .map_or(draft.len(), |length| at + length);
    markup::pairs(&draft[line..end])
        .iter()
        .any(|pair| (pair.range.end - pair.width..pair.range.end).contains(&(at - line)))
}

/// Handles the action of one format.
fn formats<A>(
    format: Format,
) -> impl Fn(&mut Composer, &A, &mut Window, &mut Context<Composer>) + 'static {
    move |composer, _, window, cx| composer.format(format, window, cx)
}

fn note_bounds(cell: &Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement + use<> {
    let cell = cell.clone();
    canvas(move |bounds, _, _| cell.set(bounds), |_, (), _, _| {})
        .absolute()
        .inset_0()
}

impl Composer {
    /// What Enter does here.
    fn hint(&self, cx: &gpui_kit::App) -> Option<&'static str> {
        match (self.purpose, Preferences::get(cx).enter_sends) {
            (Purpose::Message, true) => Some("chat.send_hint"),
            (Purpose::Reply, true) => Some("chat.new_line_hint"),
            (Purpose::Message, false) => Some("chat.line_hint"),
            (Purpose::Reply, false) => Some("chat.line_hint_short"),
            (Purpose::Edit { is_narrow: true } | Purpose::Describe, _) => None,
            (Purpose::Edit { .. }, true) => Some("chat.edit_hint"),
            (Purpose::Edit { .. }, false) => Some("chat.edit_line_hint"),
        }
    }

    /// Without room for all of the hint it goes to a second line, out of
    /// sight. Half of it would say the wrong thing.
    fn render_hint(&self, cx: &App) -> impl IntoElement + use<> {
        h_flex()
            .flex_1()
            .min_w_0()
            .h(rems(1.25))
            .flex_wrap()
            .overflow_hidden()
            .type_meta()
            .text_color(cx.theme().muted_foreground)
            .child(div().w(rems(0.0625)).h_full())
            .children(self.hint(cx).map(|hint| {
                div()
                    .id("composer-hint")
                    .test_support()
                    .flex_none()
                    .h_full()
                    .whitespace_nowrap()
                    .child(text_with(hint, "cmd", COMMAND_KEY))
            }))
    }
}

impl Render for Composer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = self.draft(cx).trim().is_empty() && self.files(cx).is_empty();
        let mention = self.can_mention(cx).then(|| Self::mention_button(cx));
        let emoji = self.emoji_button(cx);
        let attach = self.attach_button(cx);
        let format = self.formats_button(cx);
        let names = self.render_names(cx);
        let question = self.render_question(cx);
        let unknown = self.render_unknown(cx);
        let others = self.render_others(cx);
        let files = self.render_files(cx);
        let problems = self.render_problems(cx);
        let is_edit = self.is_edit();
        let (id, context) = match (is_edit, self.draft(cx).is_empty()) {
            (true, _) => ("message-editor", "Writing MessageEditor"),
            (false, true) => ("composer", "Writing EmptyComposer"),
            (false, false) => ("composer", "Writing Composer"),
        };
        let mut context = context.to_owned();
        if self.suggestions.is_some() {
            context.push_str(" Mentioning");
        }
        if self.question.is_some() || self.unknown.is_some() {
            context.push_str(" Asking");
        }
        let finish = if is_edit {
            let is_incomplete = is_empty && !self.is_optional;
            Self::edit_buttons(is_incomplete, cx).into_any_element()
        } else {
            self.send_buttons(is_empty, cx).into_any_element()
        };
        let theme = cx.theme();
        v_flex()
            .id(id)
            .test_support()
            .key_context(context.as_str())
            // The room between the buttons belongs to the field as well.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus(window, cx);
                    window.prevent_default();
                }),
            )
            .on_action(cx.listener(|this, _: &NextPerson, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousPerson, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &MentionPerson, window, cx| this.mention(window, cx)))
            .on_action(cx.listener(|this, _: &CloseSuggestions, _, cx| this.dismiss(cx)))
            .on_action(cx.listener(|this, _: &DropQuestion, _, cx| this.drop_question(cx)))
            .capture_action(cx.listener(Self::paste))
            .on_action(cx.listener(|this, _: &AttachFiles, window, cx| {
                this.choose_files(window, cx);
            }))
            .on_action(cx.listener(formats::<Bold>(Format::Bold)))
            .on_action(cx.listener(formats::<Italic>(Format::Italic)))
            .on_action(cx.listener(formats::<Strikethrough>(Format::Struck)))
            .on_action(cx.listener(formats::<Code>(Format::Code)))
            .on_action(cx.listener(formats::<BulletedList>(Format::Bullets)))
            .on_action(cx.listener(formats::<NumberedList>(Format::Numbers)))
            .on_action(cx.listener(|_, _: &EditLast, _, cx| cx.emit(ComposerEvent::EditLast)))
            .on_action(cx.listener(|_, _: &CancelEdit, _, cx| cx.emit(ComposerEvent::Cancelled)))
            .relative()
            .w_full()
            .p_2()
            .gap_1()
            .rounded(rems(1.125))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            // In the timeline it belongs to the surface instead.
            .map(|field| {
                if is_edit {
                    field.raised(cx)
                } else {
                    field.floating(cx)
                }
            })
            .child(note_bounds(&self.bounds))
            .children(names)
            .children(others)
            .child(
                div().type_message().px_1().child(
                    Textarea::new(&self.input)
                        .appearance(false)
                        .bordered(false)
                        .aria_label(self.field_label(cx)),
                ),
            )
            .children(files)
            .children(problems)
            .children(question)
            .children(unknown)
            .child(
                h_flex()
                    .gap_1()
                    .children(attach)
                    .children(mention)
                    .child(emoji)
                    .child(format)
                    .child(self.render_hint(cx))
                    .child(finish),
            )
    }
}
