//! The lines of the form that read as one sentence.

use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::Input,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    Condition, Deed, Priority, ProjectId, RuleHome, RuleProblem, RuleWord, Trigger, Weekdays,
};
use inupm_protocol::{Capability, limits};
use inupm_ui::{Choices, Locale, TypeScale, people, people_in, priority_label, text, text_with};

use super::{
    super::form_parts::{complaint, days, pick, remove, row, word},
    super::words::{chat_name, clock_time, person, project_name, stage_name, tag_name},
};

use super::{
    Act, Check, Event, MOST_LISTENS, RuleForm, channels, check_label, most_letters, project_of,
    projects, stages, tags,
};
use crate::goals::full_note;

/// Also offers what is chosen already, if it cannot be chosen any more.
fn with_current<T: PartialEq>(
    mut choices: Choices<T>,
    current: T,
    name: impl FnOnce() -> SharedString,
) -> Choices<T> {
    if !choices.iter().any(|it| it.0 == current) {
        choices.push((current, name()));
    }
    choices
}

impl RuleForm {
    pub(super) fn render_trigger(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (form, data) = (cx.weak_entity(), self.workspace.read(cx));
        let events: &[Event] = match self.home {
            RuleHome::Project(_) => &[
                Event::Created,
                Event::Status,
                Event::Late,
                Event::Tagged,
                Event::Time,
            ],
            RuleHome::Channel(_) => &[Event::Words, Event::Joined, Event::Time],
        };
        let has_tags = !tags(data).is_empty();
        let current = Event::of(&self.trigger);
        let hears_new = data.offers(Capability::NewTaskRules);
        let events = events.iter().filter(|it| match it {
            Event::Created => hears_new,
            Event::Tagged => has_tags,
            _ => true,
        });
        let events = events.map(|it| (*it, it.label())).collect();
        let events = with_current(events, current, || current.label());
        let event = pick(
            ("rule-event", 0),
            "rule.when",
            events,
            current,
            &form,
            |form, event, _, cx| form.set_event(event, cx),
            cx,
        );
        let mut parts = vec![event.into_any_element()];
        let mut below = Vec::new();
        match &self.trigger {
            Trigger::Status(id) => parts.push(
                pick(
                    ("rule-status", 0),
                    "rule.status",
                    with_current(stages(self.home, data), *id, || stage_name(*id, data)),
                    *id,
                    &form,
                    |form, id, _, _| form.trigger = Trigger::Status(id),
                    cx,
                )
                .into_any_element(),
            ),
            Trigger::Tagged(id) => parts.push(
                pick(
                    ("rule-tag", 0),
                    "rule.tag",
                    with_current(tags(data), *id, || tag_name(*id, data)),
                    *id,
                    &form,
                    |form, id, _, _| form.trigger = Trigger::Tagged(id),
                    cx,
                )
                .into_any_element(),
            ),
            Trigger::Words(_) => {
                let input = Input::new(&self.listens).aria_label(text("rule.words"));
                below.push(input.into_any_element());
                let too_many = |key, most: usize| text_with(key, "count", &most.to_string());
                let problem = match self.problem {
                    Some(RuleProblem::NoWords) => Some(text("rule.words_missing")),
                    Some(RuleProblem::ManyWords) => {
                        Some(too_many("rule.words_many", limits::RULE_WORDS))
                    }
                    Some(RuleProblem::LongWord(_)) => {
                        Some(too_many("rule.word_long", limits::RULE_WORD))
                    }
                    _ => None,
                };
                below.extend(problem.map(|words| complaint(words, cx)));
                let typed = self.listens.read(cx).value();
                let full = full_note(&typed, MOST_LISTENS, cx);
                below.extend(full.map(IntoElement::into_any_element));
            }
            Trigger::Time { days: chosen, .. } => {
                let chosen = *chosen;
                below.push(days(chosen, cx, move |day, _, cx| {
                    // An error means the dialog closed.
                    _ = form.update(cx, |form, cx| {
                        form.toggle_day(day);
                        cx.notify();
                    });
                }));
                let input = Input::new(&self.time)
                    .aria_label(text("date.time"))
                    .w(rems(6.));
                let at = row(vec![word("rule.at"), input.into_any_element()]);
                below.push(at.into_any_element());
                if self.is_time_wrong {
                    let sample = clock_time(9 * 60 + 30);
                    below.push(complaint(text_with("date.time_wrong", "time", &sample), cx));
                }
            }
            Trigger::Created | Trigger::Late | Trigger::Joined => {}
        }
        let mut all = vec![row(parts).into_any_element()];
        all.append(&mut below);
        all
    }

    /// The last day stays, because a rule without days never runs.
    pub(super) fn toggle_day(&mut self, day: u32) {
        if let Trigger::Time { days, .. } = &mut self.trigger {
            let is_on = days.contains(day);
            let others = days.iter().filter(|it| *it != day).collect::<Vec<_>>();
            let new = others.into_iter().chain((!is_on).then_some(day));
            *days = Weekdays::new(new).unwrap_or(*days);
        }
    }

    /// A colleague may have taken it out while its menu was open.
    fn set_condition(&mut self, ix: usize, to: Condition) {
        if let Some(condition) = self.conditions.get_mut(ix) {
            *condition = to;
            self.problem = None;
        }
    }

    pub(super) fn remove_condition(&mut self, ix: usize) {
        if ix < self.conditions.len() {
            self.conditions.remove(ix);
        }
    }

    /// The last one stays, because a rule without deeds does nothing.
    pub(super) fn remove_line(&mut self, ix: usize) {
        if ix < self.lines.len() && self.lines.len() > 1 {
            self.lines.remove(ix);
            self.problem = None;
        }
    }

    /// A colleague may have taken the deed out, as with a condition.
    fn set_deed(&mut self, ix: usize, set: impl FnOnce(&mut Deed)) {
        if let Some(line) = self.lines.get_mut(ix) {
            set(&mut line.deed);
            self.problem = None;
        }
    }

    pub(super) fn render_condition(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let (form, data) = (cx.weak_entity(), self.workspace.read(cx));
        let condition = self.conditions[ix];
        let current = Check::of(&condition);
        let has_tags = !tags(data).is_empty();
        let checks = self.checks().iter();
        let checks = checks.filter(|it| has_tags || **it != Check::Tag);
        let checks = checks.map(|it| (*it, check_label(*it))).collect();
        let checks = with_current(checks, current, || check_label(current));
        let check = pick(
            ("rule-check", ix),
            "rule.if",
            checks,
            current,
            &form,
            move |form, check, _, cx| {
                let condition = form.new_condition(check, cx);
                form.set_condition(ix, condition);
            },
            cx,
        );
        let value = match condition {
            Condition::Owner(id) | Condition::Author(id) => pick(
                ("rule-check-person", ix),
                "rule.person",
                with_current(people(data), id, || person(id, data)),
                id,
                &form,
                move |form, id, _, _| {
                    let condition = match condition {
                        Condition::Author(_) => Condition::Author(id),
                        _ => Condition::Owner(id),
                    };
                    form.set_condition(ix, condition);
                },
                cx,
            )
            .into_any_element(),
            Condition::Priority(it) => pick(
                ("rule-check-priority", ix),
                "rule.priority",
                Priority::ALL.map(|it| (it, priority_label(it))).to_vec(),
                it,
                &form,
                move |form, it, _, _| form.set_condition(ix, Condition::Priority(it)),
                cx,
            )
            .into_any_element(),
            Condition::Tag(id) => pick(
                ("rule-check-tag", ix),
                "rule.tag",
                with_current(tags(data), id, || tag_name(id, data)),
                id,
                &form,
                move |form, id, _, _| form.set_condition(ix, Condition::Tag(id)),
                cx,
            )
            .into_any_element(),
        };
        let gone = remove(
            ("remove-condition", ix),
            "rule.remove_condition",
            cx.listener(move |form, _, _, cx| {
                form.remove_condition(ix);
                cx.notify();
            }),
        );
        row(vec![
            check.into_any_element(),
            value,
            div().flex_1().into_any_element(),
            gone,
        ])
        .into_any_element()
    }

    pub(super) fn render_line(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let line = &self.lines[ix];
        let (form, data) = (cx.weak_entity(), self.workspace.read(cx));
        let has_task = Event::of(&self.trigger).has_task();
        let mut acts = vec![Act::Post, Act::Tell, Act::MakeTask, Act::Ask];
        if has_task {
            acts.extend([Act::Assign, Act::Status]);
            if !tags(data).is_empty() {
                acts.push(Act::Tag);
            }
        }
        let current = Act::of(&line.deed);
        let acts = acts.into_iter().map(|it| (it, it.label())).collect();
        let acts = with_current(acts, current, || current.label());
        let act = pick(
            ("rule-act", ix),
            "rule.do",
            acts,
            current,
            &form,
            move |form, act, window, cx| form.set_act(ix, act, window, cx),
            cx,
        );
        let mut parts = vec![act.into_any_element()];
        parts.extend(self.render_target(ix, cx));
        if self.lines.len() > 1 {
            parts.push(div().flex_1().into_any_element());
            parts.push(remove(
                ("remove-deed", ix),
                "rule.remove_deed",
                cx.listener(move |form, _, _, cx| {
                    form.remove_line(ix);
                    cx.notify();
                }),
            ));
        }
        let most = most_letters(&line.deed);
        let problem = match self.problem {
            Some(RuleProblem::Blank(it)) if it == ix => Some(text("rule.text_missing")),
            Some(RuleProblem::LongText(it)) if it == ix => {
                Some(text_with("rule.text_long", "count", &most.to_string()))
            }
            Some(RuleProblem::NoTask(it)) if it == ix => Some(text("rule.task_missing")),
            Some(RuleProblem::OutOfReach(it)) if it == ix => Some(text("rule.out_of_reach")),
            _ => None,
        };
        let label = match line.deed {
            Deed::MakeTask { .. } | Deed::Ask { .. } => "rule.title",
            _ => "rule.text",
        };
        v_flex()
            .gap_2()
            .child(row(parts))
            .when(line.deed.text().is_some(), |it| {
                let typed = line.words.read(cx).value();
                it.child(Input::new(&line.words).aria_label(text(label)))
                    .children(full_note(&typed, most, cx))
                    .child(self.render_fillers(ix, cx))
            })
            .children(problem.map(|words| complaint(words, cx)))
            .into_any_element()
    }

    /// Where the task of a deed is: the one that an earlier line makes, or the
    /// one that sets the rule off.
    fn project_before(&self, ix: usize) -> Option<ProjectId> {
        let made = self.lines[..ix].iter().rev().find_map(|it| match it.deed {
            Deed::MakeTask { project, .. } => Some(project),
            _ => None,
        });
        made.or_else(|| project_of(self.home))
    }

    /// What a deed is about: a channel, a project, a person, a status, a tag.
    pub(super) fn render_target(&self, ix: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (form, data) = (cx.weak_entity(), self.workspace.read(cx));
        let who = |id, project: Option<ProjectId>| {
            // Nobody gets work or words about a project that they do not see.
            let everyone = project.map_or_else(|| people(data), |it| people_in(data, it));
            pick(
                ("rule-person", ix),
                "rule.person",
                with_current(everyone, id, || person(id, data)),
                id,
                &form,
                move |form, id, _, _| {
                    form.set_deed(ix, |deed| match deed {
                        Deed::MakeTask { owner: who, .. }
                        | Deed::Assign(who)
                        | Deed::Ask { who, .. }
                        | Deed::Tell { who, .. } => *who = id,
                        _ => {}
                    });
                },
                cx,
            )
            .into_any_element()
        };
        match &self.lines[ix].deed {
            Deed::Post { chat, .. } => vec![
                pick(
                    ("rule-channel", ix),
                    "rule.channel",
                    with_current(channels(data), *chat, || chat_name(*chat, data)),
                    *chat,
                    &form,
                    move |form, id, _, _| {
                        form.set_deed(ix, |deed| {
                            if let Deed::Post { chat, .. } = deed {
                                *chat = id;
                            }
                        });
                    },
                    cx,
                )
                .into_any_element(),
            ],
            Deed::MakeTask { project, owner, .. } => vec![
                pick(
                    ("rule-project", ix),
                    "rule.project",
                    with_current(projects(data), *project, || project_name(*project, data)),
                    *project,
                    &form,
                    move |form, id, _, cx| {
                        let workspace = form.workspace.clone();
                        let data = workspace.read(cx);
                        form.set_deed(ix, |deed| {
                            if let Deed::MakeTask { project, owner, .. } = deed {
                                *project = id;
                                if !data.sees_project(*owner, id) {
                                    *owner = data.me();
                                }
                            }
                        });
                    },
                    cx,
                )
                .into_any_element(),
                word("rule.for"),
                who(*owner, Some(*project)),
            ],
            Deed::Assign(id) => {
                vec![who(*id, self.project_before(ix))]
            }
            Deed::Ask { who: id, .. } | Deed::Tell { who: id, .. } => {
                vec![who(*id, project_of(self.home))]
            }
            Deed::Status(id) => vec![
                pick(
                    ("rule-to-status", ix),
                    "rule.status",
                    with_current(stages(self.home, data), *id, || stage_name(*id, data)),
                    *id,
                    &form,
                    move |form, id, _, _| form.set_deed(ix, |deed| *deed = Deed::Status(id)),
                    cx,
                )
                .into_any_element(),
            ],
            Deed::Tag(id) => vec![
                pick(
                    ("rule-to-tag", ix),
                    "rule.tag",
                    with_current(tags(data), *id, || tag_name(*id, data)),
                    *id,
                    &form,
                    move |form, id, _, _| form.set_deed(ix, |deed| *deed = Deed::Tag(id)),
                    cx,
                )
                .into_any_element(),
            ],
        }
    }

    /// Small buttons that put a stand-in into the words.
    pub(super) fn render_fillers(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let language = usize::from(Locale::current() == Locale::English);
        let fillers = RuleWord::of(&self.trigger).iter().enumerate();
        let fillers: Vec<_> = fillers
            .map(|(nth, filler)| {
                let name = filler.names()[language];
                Button::new(("rule-filler", ix * 10 + nth))
                    .ghost()
                    .small()
                    .text_color(cx.theme().muted_foreground)
                    .label(format!("{{{name}}}"))
                    .accessibility_label(text_with("rule.insert", "word", name))
                    .on_click(cx.listener(move |form, _, window, cx| {
                        let Some(field) = form.lines.get(ix).map(|line| line.words.clone()) else {
                            return;
                        };
                        field.update(cx, |field, cx| {
                            field.replace(format!("{{{name}}}"), window, cx);
                            field.focus(window, cx);
                        });
                    }))
            })
            .collect();
        h_flex()
            .flex_wrap()
            .gap_x_1()
            .type_meta()
            .text_color(cx.theme().muted_foreground)
            .child(text("rule.fill_in"))
            .children(fillers)
            .into_any_element()
    }
}
