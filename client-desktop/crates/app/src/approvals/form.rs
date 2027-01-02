//! The form that asks for an approval.

use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, Stateful, StatefulInteractiveElement,
    Styled, Subscription, TestSupportExt, Window,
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
    Amount, ApprovalDraft, ApprovalKind, ApprovalProblem, Capability, ConversationId, Dates, Due,
    FileKind, LeaveProblem, LeaveType, MOST_FILES, MessageId, Moment, NewFile, TaskId, Workspace,
};
use inupm_tasks::{Calendar, DateField, Spot, menus::Floating, note_bounds};
use inupm_ui::{
    TypeScale, approval_icon, approval_kind_label, decimal_mark,
    files::{Picked, attach_label, choose_files, file_tile, problem_words, size_label},
    full_date_label, switch_option, text, text_with, text_with_all, work_days_label,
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
    leave: LeaveType,
    title: Entity<InputState>,
    amount: Entity<InputState>,
    note: Entity<TextareaState>,
    files: Vec<NewFile>,
    /// Why some were not taken.
    file_problems: Vec<SharedString>,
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
        let (me, first) = (data.me(), next_work_day(data));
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
                    leave: None,
                }
            },
            origin,
            days: [first; 2],
            leave: LeaveType::Annual,
            title,
            amount,
            note,
            files: Vec::new(),
            file_problems: Vec::new(),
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
            ApprovalKind::Leave { .. } => self.leave(cx),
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
            files: self.files.clone(),
            approvers: self.people.read(cx).picked().to_vec(),
            is_in_order: self.is_in_order,
            task: self.origin.task,
            chat: self.origin.chat,
        }
    }

    /// An older server would forget the type, so there it has none.
    fn leave(&self, cx: &App) -> ApprovalKind {
        let [from, to] = self.days;
        let has_types = self.workspace.read(cx).offers(Capability::LeaveTypes);
        ApprovalKind::Leave {
            from,
            to,
            leave: has_types.then_some(self.leave),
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
            ApprovalProblem::Leave(_) => self.day_focus[LAST].focus(window, cx),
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
        self.forget_leave_problem();
        cx.notify();
    }

    fn forget_leave_problem(&mut self) {
        self.problem
            .take_if(|it| matches!(it, ApprovalProblem::Leave(_)));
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

    fn add_files(&mut self, picked: Picked, cx: &mut Context<Self>) {
        let Picked {
            mut files,
            problems,
        } = picked;
        let room = MOST_FILES.saturating_sub(self.files.len());
        let left = files.split_off(room.min(files.len()));
        self.files.extend(files);
        let problems = problems
            .iter()
            .map(|(name, problem)| problem_words(name, *problem));
        let left = left
            .iter()
            .map(|file| text_with("approval.many_files", "name", &file.name));
        self.file_problems = problems.chain(left).collect();
        cx.notify();
    }

    fn render_files(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (muted, ground) = (theme.muted_foreground, theme.muted);
        let files = self.files.iter().enumerate().map(|(ix, file)| {
            let remove = text_with("files.remove_named", "name", &file.name);
            h_flex()
                .max_w_full()
                .h(rems(2.75))
                .pl_2()
                .pr_1()
                .gap_2()
                .rounded(rems(0.75))
                .bg(ground)
                .child(file_tile(FileKind::of(&file.name), 1.75, cx))
                .child(
                    div()
                        .min_w_0()
                        .max_w(rems(12.))
                        .type_meta()
                        .truncate()
                        .child(SharedString::from(&file.name)),
                )
                .child(
                    div()
                        .flex_none()
                        .type_micro()
                        .tabular()
                        .text_color(muted)
                        .child(size_label(file.size)),
                )
                .child(
                    Button::new(("remove-approval-file", ix))
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .accessibility_label(remove.clone())
                        .tooltip(remove)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if ix < this.files.len() {
                                this.files.remove(ix);
                            }
                            this.file_problems.clear();
                            cx.notify();
                        })),
                )
        });
        let files: Vec<_> = files.collect();
        let problems = self.file_problems.join(" ");
        v_flex()
            .items_start()
            .gap_2()
            .when(!files.is_empty(), |section| {
                section.child(h_flex().w_full().flex_wrap().gap_2().children(files))
            })
            .child(
                Button::new("attach-approval-files")
                    .ghost()
                    .icon(AppIcon::Paperclip)
                    .label(attach_label())
                    .on_click(cx.listener(|_, _, window, cx| {
                        choose_files(window, cx, |this: &mut Self, picked, _, cx| {
                            this.add_files(picked, cx);
                        });
                    })),
            )
            .when(!problems.is_empty(), |section| {
                section.child(
                    div()
                        .id("approval-file-problems")
                        .test_support()
                        .role(Role::Status)
                        .aria_label(problems.clone())
                        .type_meta()
                        .text_color(muted)
                        .child(problems),
                )
            })
    }

    fn render_kinds(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let [from, to] = self.days;
        let amount = Amount::whole(0);
        let kinds = [
            (
                "ask-leave",
                ApprovalKind::Leave {
                    from,
                    to,
                    leave: None,
                },
            ),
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
        switch_row("approval-kinds", text("approval.kind"), cx).children(kinds)
    }

    fn render_leave_types(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let types = [
            (
                "leave-annual",
                LeaveType::Annual,
                "approval.annual_short",
                AppIcon::TreePalm,
            ),
            (
                "leave-sick",
                LeaveType::Sick,
                "approval.sick",
                AppIcon::Thermometer,
            ),
            (
                "leave-permit",
                LeaveType::Permit,
                "approval.permit",
                AppIcon::Clock,
            ),
            (
                "leave-unpaid",
                LeaveType::Unpaid,
                "approval.unpaid_short",
                AppIcon::WalletMinimal,
            ),
        ];
        let types = types.map(|(id, leave, label, icon)| {
            let choose = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.leave = leave;
                this.forget_leave_problem();
                cx.notify();
            });
            switch_option(id, text(label), icon, self.leave == leave, true, cx, choose)
        });
        switch_row("leave-types", text("approval.leave_type"), cx).children(types)
    }

    /// How long it is, what is left of the year, and who will see it.
    fn render_leave_facts(&self, cx: &App) -> impl IntoElement + use<> {
        let (kind, data) = (self.leave(cx), self.workspace.read(cx));
        let length = work_days_label(kind, data);
        let left = data.annual_leave_left(kind).map(|left| {
            let (month, _) = Moment::new(self.days[FIRST], 12, 0).date();
            let (year, left) = (month.year.to_string(), left.to_string());
            let all = data.leave_quota(data.me()).to_string();
            let values = [("year", &*year), ("left", &*left), ("all", &*all)];
            text_with_all("approval.annual_left", &values)
        });
        let counted = [Some(length), left].into_iter().flatten();
        let counted = counted.collect::<Vec<_>>().join(" · ");
        // One on a weekend makes no difference.
        let is_free =
            |day: u32| (self.days[FIRST]..=self.days[LAST]).contains(&day) && !is_weekend(day);
        let free = data.holidays().iter().filter(|it| is_free(it.day));
        let free = free.map(|it| &*it.name).collect::<Vec<_>>().join(", ");
        let is_told = data.offers(Capability::LeaveTypes);
        v_flex()
            .gap_0p5()
            .type_meta()
            .text_color(cx.theme().muted_foreground)
            .child(
                div()
                    .id("leave-facts")
                    .test_support()
                    .tabular()
                    .child(counted),
            )
            .children((!free.is_empty()).then(|| {
                div().id("leave-holidays").test_support().child(text_with(
                    "approval.holidays_within",
                    "names",
                    &free,
                ))
            }))
            .children(is_told.then(|| text("approval.leave_told")))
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
                let has_types = self.workspace.read(cx).offers(Capability::LeaveTypes);
                let types = has_types.then(|| self.render_leave_types(cx));
                let problem = match self.problem {
                    Some(ApprovalProblem::Leave(problem)) => Some(leave_problem(problem)),
                    _ => None,
                };
                Some(
                    v_flex()
                        .gap_1p5()
                        .children(types)
                        .children(days)
                        .child(self.render_leave_facts(cx))
                        .children(problem.map(|words| complaint(words, cx)))
                        .into_any_element(),
                )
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

/// Where one of several is chosen with [`switch_option`].
fn switch_row(id: &'static str, label: SharedString, cx: &App) -> Stateful<Div> {
    h_flex()
        .id(id)
        .role(Role::TabList)
        .aria_label(label)
        .self_start()
        .p(rems(0.1875))
        .gap(rems(0.1875))
        .rounded(rems(0.8125))
        .bg(cx.theme().tab_bar_segmented)
}

fn leave_problem(problem: LeaveProblem) -> &'static str {
    match problem {
        LeaveProblem::WrongDays => "approval.wrong_days",
        LeaveProblem::TooLong => "approval.leave_long",
        LeaveProblem::NoWorkDay => "approval.no_work_day",
        LeaveProblem::Clash => "approval.leave_clash",
        LeaveProblem::NoneLeft => "approval.none_left",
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

fn is_weekend(day: u32) -> bool {
    Moment::new(day, 0, 0).weekday() > 4
}

fn next_work_day(data: &Workspace) -> u32 {
    let mut day = data.now().day() + 1;
    while is_weekend(day) || data.is_holiday(day) {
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
        let takes_files = self.workspace.read(cx).offers(Capability::ApprovalFiles);
        let files = takes_files.then(|| self.render_files(cx));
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
            .children(files)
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
