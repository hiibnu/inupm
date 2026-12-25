//! The form of a rule. It reads as one sentence with words that can be changed.

mod sentence;

use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Styled, TestSupportExt, Window,
    component::{
        ActiveTheme, IconName, Sizable,
        button::Button,
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    prelude::FluentBuilder,
};
use inupm_domain::{
    Condition, Deed, MOST_CONDITIONS, MOST_DEEDS, Priority, ProjectId, RuleHome, RulePlan,
    RuleProblem, StageId, TagId, TaskStatus, Trigger, Weekdays, Workspace,
};
use inupm_tasks::time_from;
use inupm_ui::{Choices, stage_label, text, text_with};

use super::{
    form_parts::{add, clause, complaint, pick, row},
    recipes::channel,
    rehearsal::rehearsal,
    words::{clock_time, home_name},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Status,
    Late,
    Tagged,
    Words,
    Joined,
    Time,
}

impl Event {
    fn of(trigger: &Trigger) -> Self {
        match trigger {
            Trigger::Status(_) => Self::Status,
            Trigger::Late => Self::Late,
            Trigger::Tagged(_) => Self::Tagged,
            Trigger::Words(_) => Self::Words,
            Trigger::Joined => Self::Joined,
            Trigger::Time { .. } => Self::Time,
        }
    }

    fn label(self) -> SharedString {
        text(match self {
            Self::Status => "rule.event_status",
            Self::Late => "rule.event_late",
            Self::Tagged => "rule.event_tagged",
            Self::Words => "rule.event_words",
            Self::Joined => "rule.event_joined",
            Self::Time => "rule.event_time",
        })
    }

    const fn has_task(self) -> bool {
        matches!(self, Self::Status | Self::Late | Self::Tagged)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    Owner,
    Priority,
    Tag,
    Author,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Post,
    Tell,
    MakeTask,
    Ask,
    Assign,
    Status,
    Tag,
}

impl Act {
    fn of(deed: &Deed) -> Self {
        match deed {
            Deed::Post { .. } => Self::Post,
            Deed::MakeTask { .. } => Self::MakeTask,
            Deed::Assign(_) => Self::Assign,
            Deed::Status(_) => Self::Status,
            Deed::Tag(_) => Self::Tag,
            Deed::Ask { .. } => Self::Ask,
            Deed::Tell { .. } => Self::Tell,
        }
    }

    fn label(self) -> SharedString {
        text(match self {
            Self::Post => "rule.act_post",
            Self::Tell => "rule.act_tell",
            Self::MakeTask => "rule.act_task",
            Self::Ask => "rule.act_ask",
            Self::Assign => "rule.act_assign",
            Self::Status => "rule.act_status",
            Self::Tag => "rule.act_tag",
        })
    }
}

/// A deed while it is written. The words live in the field.
struct Line {
    deed: Deed,
    words: Entity<InputState>,
}

pub struct RuleForm {
    workspace: Entity<Workspace>,
    name: Entity<InputState>,
    home: RuleHome,
    /// The words and the time are in the fields.
    trigger: Trigger,
    listens: Entity<InputState>,
    time: Entity<InputState>,
    conditions: Vec<Condition>,
    lines: Vec<Line>,
    problem: Option<RuleProblem>,
    is_time_wrong: bool,
    /// Whether it shows what the rule would do.
    is_tried: bool,
}

fn field(hint: &str, value: String, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let hint = text(hint);
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(hint)
            .default_value(value)
    })
}

impl RuleForm {
    pub fn new(
        workspace: Entity<Workspace>,
        plan: RulePlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = field("rule.name_hint", plan.name.to_string(), window, cx);
        let (words, minute) = match &plan.trigger {
            Trigger::Words(words) => (words.join(", "), 9 * 60),
            Trigger::Time { minute, .. } => (String::new(), *minute),
            _ => (String::new(), 9 * 60),
        };
        let listens = field("rule.words_hint", words, window, cx);
        let time = field("rule.time_hint", clock_time(minute).to_string(), window, cx);
        let deeds = plan.deeds.into_iter();
        let lines = deeds.map(|deed| Line::new(deed, window, cx)).collect();
        for field in [&name, &listens, &time] {
            // What the rule would do depends on what is typed.
            cx.observe(field, |_, _, cx| cx.notify()).detach();
        }
        Self {
            workspace,
            name,
            home: plan.home,
            trigger: plan.trigger,
            listens,
            time,
            conditions: plan.conditions,
            lines,
            problem: None,
            is_time_wrong: false,
            is_tried: false,
        }
    }

    /// An empty rule in a place, or in the first one where rules are allowed.
    pub fn blank(place: Option<RuleHome>, data: &Workspace) -> Option<RulePlan> {
        let home = place
            .filter(|home| data.can_make_rules(*home))
            .or_else(|| homes(data).first().map(|choice| choice.0))?;
        let chat = channel(Some(home), project_of(home), data);
        let deed = match chat {
            Some(chat) => Deed::Post {
                chat,
                text: String::new(),
            },
            None => Deed::Tell {
                who: data.me(),
                text: String::new(),
            },
        };
        Some(RulePlan {
            name: "".into(),
            home,
            trigger: first_trigger(home, data),
            conditions: Vec::new(),
            deeds: vec![deed],
        })
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    /// The rule as it stands. A time that cannot be read is `None`.
    fn read(&self, cx: &App) -> Option<RulePlan> {
        let trigger = match &self.trigger {
            Trigger::Words(_) => {
                let typed = self.listens.read(cx).value();
                Trigger::Words(
                    typed
                        .split(',')
                        .map(|word| Arc::from(word.trim()))
                        .collect(),
                )
            }
            Trigger::Time { days, .. } => {
                let (hour, minute) = time_from(&self.time.read(cx).value())?;
                Trigger::Time {
                    days: *days,
                    minute: hour * 60 + minute,
                }
            }
            other => other.clone(),
        };
        Some(RulePlan {
            name: self.name.read(cx).value().as_ref().into(),
            home: self.home,
            trigger,
            conditions: self.conditions.clone(),
            deeds: self.lines.iter().map(|line| line.read(cx)).collect(),
        })
    }

    /// The finished rule. Otherwise the form says what is missing.
    pub fn plan(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<RulePlan> {
        let plan = self.read(cx);
        self.is_time_wrong = plan.is_none();
        if self.is_time_wrong {
            self.time.update(cx, |time, cx| time.focus(window, cx));
            cx.notify();
        }
        plan
    }

    /// Says what is missing and goes there.
    pub fn refuse(&mut self, problem: RuleProblem, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        let field = match problem {
            RuleProblem::NoName | RuleProblem::LongName => Some(&self.name),
            RuleProblem::NoWords => Some(&self.listens),
            RuleProblem::Blank(ix) => self.lines.get(ix).map(|line| &line.words),
            _ => None,
        };
        if let Some(field) = field.cloned() {
            field.update(cx, |field, cx| field.focus(window, cx));
        }
        cx.notify();
    }

    // Changes

    fn set_home(&mut self, home: RuleHome, cx: &mut Context<Self>) {
        let is_same_kind = matches!(
            (self.home, home),
            (RuleHome::Channel(_), RuleHome::Channel(_))
                | (RuleHome::Project(_), RuleHome::Project(_))
        );
        let data = self.workspace.read(cx);
        let old = std::mem::replace(&mut self.home, home);
        if !is_same_kind {
            if !matches!(self.trigger, Trigger::Time { .. }) {
                self.set_trigger(first_trigger(home, data));
            }
            return;
        }
        // A status of the other project stands for the one like it here.
        if let RuleHome::Project(project) = home {
            let like = |id: StageId| {
                let kind = data.stage(id).map_or(TaskStatus::Done, |stage| stage.kind);
                data.stage_for(project, kind)
            };
            if let Trigger::Status(id) = &mut self.trigger {
                *id = like(*id);
            }
            for line in &mut self.lines {
                if let Deed::Status(id) = &mut line.deed {
                    *id = like(*id);
                }
            }
        }
        // Whoever moves a rule to another channel means that one.
        if let (RuleHome::Channel(old), RuleHome::Channel(new)) = (old, home) {
            for line in &mut self.lines {
                if let Deed::Post { chat, .. } = &mut line.deed
                    && *chat == old
                {
                    *chat = new;
                }
            }
        }
    }

    fn set_event(&mut self, event: Event, cx: &App) {
        if event == Event::of(&self.trigger) {
            return;
        }
        let data = self.workspace.read(cx);
        let trigger = match event {
            Event::Status => first_trigger(self.home, data),
            Event::Late => Trigger::Late,
            Event::Tagged => Trigger::Tagged(tags(data).first().map_or(TagId(0), |it| it.0)),
            Event::Words => Trigger::Words(Vec::new()),
            Event::Joined => Trigger::Joined,
            Event::Time => Trigger::Time {
                days: Weekdays::WORK_DAYS,
                minute: 0,
            },
        };
        self.set_trigger(trigger);
    }

    /// Conditions and deeds that no longer fit go.
    fn set_trigger(&mut self, trigger: Trigger) {
        let before = self.trigger.has_task();
        let has_task = trigger.has_task();
        if before != has_task || !matches!(trigger, Trigger::Words(_)) && !has_task {
            self.conditions.clear();
        }
        if !has_task {
            self.lines.retain(|line| !line.deed.needs_task());
        }
        self.trigger = trigger;
        self.problem = None;
    }

    fn checks(&self) -> &'static [Check] {
        match &self.trigger {
            trigger if trigger.has_task() => &[Check::Owner, Check::Priority, Check::Tag],
            Trigger::Words(_) => &[Check::Author],
            _ => &[],
        }
    }

    fn new_condition(&self, check: Check, cx: &App) -> Condition {
        let data = self.workspace.read(cx);
        match check {
            Check::Owner => Condition::Owner(data.me()),
            Check::Priority => Condition::Priority(Priority::Urgent),
            Check::Tag => Condition::Tag(tags(data).first().map_or(TagId(0), |it| it.0)),
            Check::Author => Condition::Author(data.me()),
        }
    }

    fn new_deed(&self, act: Act, cx: &App) -> Deed {
        let data = self.workspace.read(cx);
        let (me, text) = (data.me(), String::new());
        let project = project_of(self.home);
        match act {
            Act::Post => match channel(Some(self.home), project, data) {
                Some(chat) => Deed::Post { chat, text },
                None => Deed::Tell { who: me, text },
            },
            Act::Tell => Deed::Tell { who: me, text },
            Act::Ask => Deed::Ask {
                who: me,
                title: text,
            },
            Act::MakeTask => {
                let own = match self.home {
                    RuleHome::Channel(id) => data
                        .conversation(id)
                        .and_then(|chat| data.channel_project(chat.id)),
                    RuleHome::Project(id) => Some(id),
                };
                let first = || projects(data).first().map(|it| it.0);
                match own.or_else(first) {
                    Some(project) => Deed::MakeTask {
                        project,
                        title: text,
                        owner: me,
                    },
                    None => Deed::Tell { who: me, text },
                }
            }
            Act::Assign => Deed::Assign(me),
            Act::Status => Deed::Status(project.map_or(StageId(0), |project| {
                data.stage_for(project, TaskStatus::Done)
            })),
            Act::Tag => Deed::Tag(tags(data).first().map_or(TagId(0), |it| it.0)),
        }
    }

    fn set_act(&mut self, ix: usize, act: Act, cx: &App) {
        let deed = self.new_deed(act, cx);
        if let Some(line) = self.lines.get_mut(ix) {
            line.deed = deed;
            self.problem = None;
        }
    }

    // What it looks like

    fn render_try(&self, cx: &mut Context<Self>) -> AnyElement {
        let button = Button::new("try-rule")
            .outline()
            .border_color(cx.theme().border)
            .icon(IconName::Eye)
            .label(text(if self.is_tried {
                "rule.try_close"
            } else {
                "rule.try"
            }))
            .on_click(cx.listener(|form, _, _, cx| {
                form.is_tried = !form.is_tried;
                cx.notify();
            }));
        let data = self.workspace.read(cx);
        let shown = self.is_tried.then(|| match self.read(cx) {
            Some(plan) => rehearsal(&plan, data, cx).into_any_element(),
            None => complaint(
                text_with("date.time_wrong", "time", &clock_time(9 * 60 + 30)),
                cx,
            ),
        });
        v_flex()
            .gap_3()
            .child(h_flex().child(button))
            .children(shown)
            .into_any_element()
    }
}

impl Line {
    fn new(deed: Deed, window: &mut Window, cx: &mut Context<RuleForm>) -> Self {
        let words = deed.text().unwrap_or_default().to_owned();
        let words = field("rule.text_hint", words, window, cx);
        cx.observe(&words, |_, _, cx| cx.notify()).detach();
        Self { deed, words }
    }

    fn read(&self, cx: &App) -> Deed {
        let mut deed = self.deed.clone();
        match &mut deed {
            Deed::Post { text, .. } | Deed::Tell { text, .. } => {
                *text = self.words.read(cx).value().to_string();
            }
            Deed::MakeTask { title, .. } | Deed::Ask { title, .. } => {
                *title = self.words.read(cx).value().to_string();
            }
            Deed::Assign(_) | Deed::Status(_) | Deed::Tag(_) => {}
        }
        deed
    }
}

fn check_label(check: Check) -> SharedString {
    text(match check {
        Check::Owner => "rule.check_owner",
        Check::Priority => "rule.check_priority",
        Check::Tag => "rule.check_tag",
        Check::Author => "rule.check_author",
    })
}

fn project_of(home: RuleHome) -> Option<ProjectId> {
    match home {
        RuleHome::Project(id) => Some(id),
        RuleHome::Channel(_) => None,
    }
}

fn first_trigger(home: RuleHome, data: &Workspace) -> Trigger {
    match home {
        RuleHome::Project(id) => Trigger::Status(data.stage_for(id, TaskStatus::Blocked)),
        RuleHome::Channel(_) => Trigger::Words(Vec::new()),
    }
}

/// Every place where the current member may make rules, projects first.
pub fn homes(data: &Workspace) -> Choices<RuleHome> {
    let projects = projects(data).into_iter();
    let projects = projects.map(|(id, name)| (RuleHome::Project(id), name));
    let channels = channels(data).into_iter();
    let channels = channels.map(|(id, name)| (RuleHome::Channel(id), name));
    projects
        .chain(channels)
        .filter(|(home, _)| data.can_make_rules(*home))
        .collect()
}

fn projects(data: &Workspace) -> Choices<ProjectId> {
    let projects = data.projects().into_iter();
    projects
        .map(|project| (project.id, (&project.name).into()))
        .collect()
}

pub fn channels(data: &Workspace) -> Choices<inupm_domain::ConversationId> {
    let chats = data.joined_conversations();
    chats
        .filter(|chat| chat.is_channel() && data.can_write(chat.id))
        .map(|chat| (chat.id, chat.title().into()))
        .collect()
}

fn stages(home: RuleHome, data: &Workspace) -> Choices<StageId> {
    let RuleHome::Project(project) = home else {
        return Vec::new();
    };
    let stages = data.stages(project);
    stages.map(|it| (it.id, stage_label(it))).collect()
}

fn tags(data: &Workspace) -> Choices<TagId> {
    let tags = data.used_tags().into_iter();
    tags.map(|tag| (tag.id, (&tag.name).into())).collect()
}

impl Render for RuleForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = match self.problem {
            Some(RuleProblem::NoName) => Some("rule.name_missing"),
            Some(RuleProblem::LongName) => Some("rule.name_long"),
            Some(RuleProblem::NotAllowed) => Some("rule.not_allowed"),
            _ => None,
        };
        let data = self.workspace.read(cx);
        let mut places = homes(data);
        if !places.iter().any(|place| place.0 == self.home) {
            places.push((self.home, home_name(self.home, data)));
        }
        let home = pick(
            ("rule-home", 0),
            "rule.in",
            places,
            self.home,
            &cx.weak_entity(),
            |form, home, _, cx| form.set_home(home, cx),
            cx,
        );
        let trigger = self.render_trigger(cx);
        let mut conditions: Vec<_> = (0..self.conditions.len())
            .map(|ix| self.render_condition(ix, cx))
            .collect();
        let can_check = !self.checks().is_empty();
        if can_check && conditions.len() < MOST_CONDITIONS {
            conditions.push(add(
                "add-condition",
                "rule.add_condition",
                cx,
                cx.listener(|form, _, _, cx| {
                    if let Some(first) = form.checks().first() {
                        let condition = form.new_condition(*first, cx);
                        form.conditions.push(condition);
                        cx.notify();
                    }
                }),
            ));
        }
        let mut deeds: Vec<_> = (0..self.lines.len())
            .map(|ix| self.render_line(ix, cx))
            .collect();
        if self.problem == Some(RuleProblem::NoDeed) {
            deeds.push(complaint(text("rule.deed_missing"), cx));
        }
        if deeds.len() < MOST_DEEDS {
            deeds.push(add(
                "add-deed",
                "rule.add_deed",
                cx,
                cx.listener(|form, _, window, cx| {
                    let deed = form.new_deed(Act::Tell, cx);
                    let line = Line::new(deed, window, cx);
                    form.lines.push(line);
                    cx.notify();
                }),
            ));
        }
        v_flex()
            .id("rule-form")
            .test_support()
            .pt_2()
            .gap_5()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(Input::new(&self.name).large().aria_label(text("rule.name")))
                    .children(problem.map(|words| complaint(text(words), cx))),
            )
            .child(clause(
                "rule.in",
                vec![row(vec![home.into_any_element()]).into_any_element()],
                cx,
            ))
            .child(clause("rule.when", trigger, cx))
            .when(can_check, |form| {
                form.child(clause("rule.if", conditions, cx))
            })
            .child(clause("rule.do", deeds, cx))
            .child(self.render_try(cx))
    }
}
