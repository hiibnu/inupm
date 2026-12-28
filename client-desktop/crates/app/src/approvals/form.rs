//! The form that asks for an approval.

use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState, Textarea, TextareaState},
        switch::Switch,
        v_flex,
    },
    div, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_channels::PeoplePicker;
use inupm_domain::{
    Amount, ApprovalDraft, ApprovalKind, ApprovalProblem, ConversationId, Dates, Due, MessageId,
    Moment, TaskId, Workspace,
};
use inupm_tasks::{Calendar, DateField, Spot, menus::Floating, note_bounds};
use inupm_ui::{
    TypeScale, approval_icon, approval_kind_label, decimal_mark, full_date_label, switch_option,
    text,
};

/// Where a request comes from, which it stays tied to.
#[derive(Clone, Debug, Default)]
pub struct Origin {
    pub title: String,
    pub task: Option<TaskId>,
    pub chat: Option<(ConversationId, Option<MessageId>)>,
}

/// The first and the last day, as places of what belongs to them.
const FIRST: usize = 0;
const LAST: usize = 1;

pub struct ApprovalForm {
    workspace: Entity<Workspace>,
    origin: Origin,
    /// Holds the days while another kind is chosen too.
    kind: ApprovalKind,
    days: [u32; 2],
    title: Entity<InputState>,
    amount: Entity<InputState>,
    note: Entity<TextareaState>,
    people: Entity<PeoplePicker>,
    is_in_order: bool,
    problem: Option<ApprovalProblem>,
    spots: [Spot; 2],
    day_focus: [FocusHandle; 2],
    calendar: Option<Floating>,
    _subscription: Subscription,
}

impl ApprovalForm {
    pub fn new(
        workspace: Entity<Workspace>,
        origin: Origin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = workspace.read(cx);
        let (me, first) = (data.me(), next_work_day(data.now()));
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("approval.what"))
                .default_value(origin.title.clone())
        });
        let amount =
            cx.new(|cx| InputState::new(window, cx).placeholder(text("approval.amount_hint")));
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(text("approval.note_hint"))
        });
        let people = cx.new(|cx| {
            let nobody_yet = vec![me];
            PeoplePicker::new(
                workspace.clone(),
                nobody_yet,
                "channel.find_people",
                window,
                cx,
            )
        });
        // Whether an order makes sense depends on how many people there are.
        let subscription = cx.observe(&people, |_, _, cx| cx.notify());
        Self {
            workspace,
            kind: if origin.task.is_some() || origin.chat.is_some() {
                ApprovalKind::Other
            } else {
                ApprovalKind::Leave {
                    from: first,
                    to: first,
                }
            },
            origin,
            days: [first; 2],
            title,
            amount,
            note,
            people,
            is_in_order: false,
            problem: None,
            spots: Default::default(),
            day_focus: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
            calendar: None,
            _subscription: subscription,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |title, cx| title.focus(window, cx));
    }

    pub fn draft(&self, cx: &App) -> ApprovalDraft {
        let typed = self.amount.read(cx).value();
        let kind = match self.kind {
            ApprovalKind::Leave { .. } => {
                let [from, to] = self.days;
                ApprovalKind::Leave { from, to }
            }
            ApprovalKind::Purchase { .. } => {
                let typed = typed.trim().trim_start_matches("Rp").trim();
                // What cannot be read is worth nothing, which the rules refuse.
                let amount = Amount::parse(typed, decimal_mark()).unwrap_or(Amount::whole(0));
                ApprovalKind::Purchase { amount }
            }
            kind => kind,
        };
        ApprovalDraft {
            kind,
            title: self.title.read(cx).value().into(),
            note: self.note.read(cx).value().into(),
            approvers: self.people.read(cx).picked().to_vec(),
            is_in_order: self.is_in_order,
            task: self.origin.task,
            chat: self.origin.chat,
        }
    }

    /// Says what is missing and goes there.
    pub fn refuse(
        &mut self,
        problem: ApprovalProblem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.problem = Some(problem);
        match problem {
            ApprovalProblem::NoTitle | ApprovalProblem::LongTitle => self.focus(window, cx),
            ApprovalProblem::NoAmount => {
                self.amount.update(cx, |it, cx| it.focus(window, cx));
            }
            ApprovalProblem::LongNote => {
                self.note.update(cx, |it, cx| it.focus(window, cx));
            }
            ApprovalProblem::ManyApprovers => {
                self.people.update(cx, |it, cx| it.focus(window, cx));
            }
            ApprovalProblem::WrongDays => self.day_focus[LAST].focus(window, cx),
            ApprovalProblem::NoApprover => {
                self.people.update(cx, |people, cx| {
                    // This also says there who is missing.
                    people.people(cx);
                    people.focus(window, cx);
                });
            }
        }
        cx.notify();
    }

    fn set_day(&mut self, ix: usize, day: u32, cx: &mut Context<Self>) {
        self.days[ix] = day;
        // The other day follows, so a leave never ends before it starts.
        if ix == FIRST {
            self.days[LAST] = self.days[LAST].max(day);
        } else {
            self.days[FIRST] = self.days[FIRST].min(day);
        }
        cx.notify();
    }

    fn open_calendar(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = self.spots[ix].get() else {
            return;
        };
        let dates = Dates {
            start: None,
            due: Some(Due::on(self.days[ix])),
        };
        let form = cx.weak_entity();
        self.calendar = Some(Calendar::open(
            button.bottom_left() + point(px(0.), px(4.)),
            (self.workspace.read(cx).now(), dates, DateField::Needed),
            self.day_focus[ix].clone(),
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |dates, _, cx| {
                if let Some(due) = dates.due {
                    // An error means the dialog closed.
                    _ = form.update(cx, |form, cx| form.set_day(ix, due.day(), cx));
                }
            },
        ));
        cx.notify();
    }

    fn render_kinds(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let [from, to] = self.days;
        let amount = Amount::whole(0);
        let kinds = [
            ("ask-leave", ApprovalKind::Leave { from, to }),
            ("ask-purchase", ApprovalKind::Purchase { amount }),
            ("ask-document", ApprovalKind::Document),
            ("ask-other", ApprovalKind::Other),
        ];
        let chosen = std::mem::discriminant(&self.kind);
        let kinds = kinds.map(|(id, kind)| {
            switch_option(
                id,
                approval_kind_label(kind),
                approval_icon(kind),
                std::mem::discriminant(&kind) == chosen,
                true,
                cx,
                cx.listener(move |this, click, window, cx| {
                    this.kind = kind;
                    this.problem = None;
                    // The keyboard stays on the row, to go on to the next kind.
                    if matches!(click, ClickEvent::Mouse(_)) {
                        this.focus(window, cx);
                    }
                    cx.notify();
                }),
            )
        });
        h_flex().child(
            h_flex()
                .id("approval-kinds")
                .role(Role::TabList)
                .aria_label(text("approval.kind"))
                .p(rems(0.1875))
                .gap(rems(0.1875))
                .rounded(rems(0.8125))
                .bg(cx.theme().tab_bar_segmented)
                .children(kinds),
        )
    }

    fn render_day(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (id, label) = if ix == FIRST {
            ("leave-from", text("approval.from"))
        } else {
            ("leave-to", text("approval.to"))
        };
        let muted = cx.theme().muted_foreground;
        let value = full_date_label(Moment::new(self.days[ix], 12, 0));
        let button = Button::new(id)
            .track_focus(&self.day_focus[ix])
            .ghost()
            .accessibility_label(format!("{label}: {value}"))
            .child(
                h_flex()
                    .gap_2()
                    .child(value)
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open_calendar(ix, window, cx)));
        h_flex()
            .min_h(rems(2.75))
            .gap_3()
            .type_row()
            .child(Icon::new(AppIcon::Calendar).small().text_color(muted))
            .child(div().flex_none().w(rems(6.)).text_color(muted).child(label))
            .child(
                h_flex()
                    .relative()
                    .child(note_bounds(&self.spots[ix]))
                    .child(button),
            )
    }

    /// What only this kind of request needs.
    fn render_fields(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.kind {
            ApprovalKind::Leave { .. } => {
                let days = [FIRST, LAST].map(|ix| self.render_day(ix, cx).into_any_element());
                Some(v_flex().children(days).into_any_element())
            }
            ApprovalKind::Purchase { .. } => {
                let muted = cx.theme().muted_foreground;
                let field = Input::new(&self.amount)
                    .large()
                    .aria_label(text("approval.amount"))
                    .prefix(div().type_row().text_color(muted).child("Rp"));
                let is_wrong = self.problem == Some(ApprovalProblem::NoAmount);
                Some(
                    v_flex()
                        .gap_1p5()
                        .child(field)
                        .when(is_wrong, |field| {
                            field.child(complaint("approval.amount_missing", cx))
                        })
                        .into_any_element(),
                )
            }
            ApprovalKind::Document | ApprovalKind::Other => None,
        }
    }
}

fn complaint(words: &str, cx: &App) -> impl IntoElement + use<> {
    div()
        .id("approval-problem")
        .test_support()
        .role(Role::Alert)
        .type_meta()
        .text_color(cx.theme().danger)
        .child(text(words))
}

fn next_work_day(now: Moment) -> u32 {
    let mut day = now.day() + 1;
    while Moment::new(day, 0, 0).weekday() > 4 {
        day += 1;
    }
    day
}

impl Render for ApprovalForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let of_title = match self.problem {
            Some(ApprovalProblem::NoTitle) => Some("approval.what_missing"),
            Some(ApprovalProblem::LongTitle) => Some("approval.what_long"),
            _ => None,
        };
        let is_note_long = self.problem == Some(ApprovalProblem::LongNote);
        let of_note = is_note_long.then_some("approval.note_long");
        let are_many = self.problem == Some(ApprovalProblem::ManyApprovers);
        let of_people = are_many.then_some("approval.many_approvers");
        let muted = cx.theme().muted_foreground;
        let has_order = self.people.read(cx).picked().len() > 1;
        let label: SharedString = text("approval.in_order");
        v_flex()
            .id("approval-form")
            .test_support()
            .pt_2()
            .gap_4()
            .child(self.render_kinds(cx))
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Input::new(&self.title)
                            .large()
                            .aria_label(text("approval.what")),
                    )
                    .children(of_title.map(|words| complaint(words, cx))),
            )
            .children(self.render_fields(cx))
            .child(
                v_flex()
                    .gap_1p5()
                    .child(Textarea::new(&self.note).aria_label(text("approval.note")))
                    .children(of_note.map(|words| complaint(words, cx))),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .type_meta()
                            .text_color(muted)
                            .child(text("approval.approvers")),
                    )
                    .child(self.people.clone())
                    .children(of_people.map(|words| complaint(words, cx))),
            )
            .when(has_order, |form| {
                form.child(
                    h_flex()
                        .gap_3()
                        .type_row()
                        .child(
                            Switch::new("approval-in-order")
                                .checked(self.is_in_order)
                                .accessibility_label(label.clone())
                                .on_change(cx.listener(|this, is_on: &bool, _, cx| {
                                    this.is_in_order = *is_on;
                                    cx.notify();
                                })),
                        )
                        .child(label),
                )
            })
            .children(self.calendar.as_ref().map(Floating::render))
    }
}
