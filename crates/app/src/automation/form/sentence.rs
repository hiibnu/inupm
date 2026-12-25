//! The lines of the form that read as one sentence.

use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, Styled,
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
use inupm_domain::{Condition, Deed, Priority, RuleHome, RuleProblem, RuleWord, Trigger, Weekdays};
use inupm_ui::{Choices, Locale, TypeScale, people, priority_label, text, text_with};

use super::{
    super::form_parts::{complaint, days, pick, remove, row, word},
    super::words::clock_time,
};

use super::{Act, Check, Event, RuleForm, channels, check_label, projects, stages, tags};

impl RuleForm {
    pub(super) fn render_trigger(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (form, data) = (cx.weak_entity(), self.workspace.read(cx));
        let events: &[Event] = match self.home {
            RuleHome::Project(_) => &[Event::Status, Event::Late, Event::Tagged, Event::Time],
            RuleHome::Channel(_) => &[Event::Words, Event::Joined, Event::Time],
        };
        let has_tags = !tags(data).is_empty();
        let events = events.iter().filter(|it| has_tags || **it != Event::Tagged);
        let events: Choices<Event> = events.map(|it| (*it, it.label())).collect();
        let event = pick(
            ("rule-event", 0),
            "rule.when",
            events,
            Event::of(&self.trigger),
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
                    stages(self.home, data),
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
                    tags(data),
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
                if self.problem == Some(RuleProblem::NoWords) {
                    below.push(complaint(text("rule.words_missing"), cx));
                }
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
            Trigger::Late | Trigger::Joined => {}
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

    pub(super) fn render_condition(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let (form, data) = (cx.weak_entity(), self.workspace.read(cx));
        let condition = self.conditions[ix];
        let current = match condition {
            Condition::Owner(_) => Check::Owner,
            Condition::Priority(_) => Check::Priority,
            Condition::Tag(_) => Check::Tag,
            Condition::Author(_) => Check::Author,
        };
        let has_tags = !tags(data).is_empty();
        let checks = self.checks().iter();
        let checks = checks.filter(|it| has_tags || **it != Check::Tag);
        let checks: Choices<Check> = checks.map(|it| (*it, check_label(*it))).collect();
        let check = pick(
            ("rule-check", ix),
            "rule.if",
            checks,
            current,
            &form,
            move |form, check, _, cx| form.conditions[ix] = form.new_condition(check, cx),
            cx,
        );
        let value = match condition {
            Condition::Owner(id) | Condition::Author(id) => pick(
                ("rule-check-person", ix),
                "rule.person",
                people(data),
                id,
                &form,
                move |form, id, _, _| {
                    form.conditions[ix] = match form.conditions[ix] {
                        Condition::Author(_) => Condition::Author(id),
                        _ => Condition::Owner(id),
                    }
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
                move |form, it, _, _| form.conditions[ix] = Condition::Priority(it),
                cx,
            )
            .into_any_element(),
            Condition::Tag(id) => pick(
                ("rule-check-tag", ix),
                "rule.tag",
                tags(data),
                id,
                &form,
                move |form, id, _, _| form.conditions[ix] = Condition::Tag(id),
                cx,
            )
            .into_any_element(),
        };
        let gone = remove(
            ("remove-condition", ix),
            "rule.remove_condition",
            cx.listener(move |form, _, _, cx| {
                form.conditions.remove(ix);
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
        let acts: Choices<Act> = acts.into_iter().map(|it| (it, it.label())).collect();
        let act = pick(
            ("rule-act", ix),
            "rule.do",
            acts,
            Act::of(&line.deed),
            &form,
            move |form, act, _, cx| form.set_act(ix, act, cx),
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
                    form.lines.remove(ix);
                    form.problem = None;
                    cx.notify();
                }),
            ));
        }
        let is_blank = self.problem == Some(RuleProblem::Blank(ix));
        let label = match line.deed {
            Deed::MakeTask { .. } | Deed::Ask { .. } => "rule.title",
            _ => "rule.text",
        };
        v_flex()
            .gap_2()
            .child(row(parts))
            .when(line.deed.text().is_some(), |it| {
                it.child(Input::new(&line.words).aria_label(text(label)))
                    .child(self.render_fillers(ix, cx))
            })
            .when(is_blank, |it| {
                it.child(complaint(text("rule.text_missing"), cx))
            })
            .into_any_element()
    }

    /// What a deed is about: a channel, a project, a person, a status, a tag.
    pub(super) fn render_target(&self, ix: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (form, data) = (cx.weak_entity(), self.workspace.read(cx));
        let person = |id| {
            pick(
                ("rule-person", ix),
                "rule.person",
                people(data),
                id,
                &form,
                move |form, id, _, _| match &mut form.lines[ix].deed {
                    Deed::MakeTask { owner: who, .. }
                    | Deed::Assign(who)
                    | Deed::Ask { who, .. }
                    | Deed::Tell { who, .. } => *who = id,
                    _ => {}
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
                    channels(data),
                    *chat,
                    &form,
                    move |form, id, _, _| {
                        if let Deed::Post { chat, .. } = &mut form.lines[ix].deed {
                            *chat = id;
                        }
                    },
                    cx,
                )
                .into_any_element(),
            ],
            Deed::MakeTask { project, owner, .. } => vec![
                pick(
                    ("rule-project", ix),
                    "rule.project",
                    projects(data),
                    *project,
                    &form,
                    move |form, id, _, _| {
                        if let Deed::MakeTask { project, .. } = &mut form.lines[ix].deed {
                            *project = id;
                        }
                    },
                    cx,
                )
                .into_any_element(),
                word("rule.for"),
                person(*owner),
            ],
            Deed::Assign(who) | Deed::Ask { who, .. } | Deed::Tell { who, .. } => {
                vec![person(*who)]
            }
            Deed::Status(id) => vec![
                pick(
                    ("rule-to-status", ix),
                    "rule.status",
                    stages(self.home, data),
                    *id,
                    &form,
                    move |form, id, _, _| form.lines[ix].deed = Deed::Status(id),
                    cx,
                )
                .into_any_element(),
            ],
            Deed::Tag(id) => vec![
                pick(
                    ("rule-to-tag", ix),
                    "rule.tag",
                    tags(data),
                    *id,
                    &form,
                    move |form, id, _, _| form.lines[ix].deed = Deed::Tag(id),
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
                        let field = form.lines[ix].words.clone();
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
