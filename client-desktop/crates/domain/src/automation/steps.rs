//! The deeds of a rule: what each of them would do, and doing it.

use std::{cell::Cell, sync::Arc};

use super::{Deed, Effect, Failure, Rule, RulePlan, RuleSubject, RuleWord};
use crate::{
    ApprovalDraft, ApprovalKind, ChatLine, InboxReason, InboxSource, MemberId, ProjectId, Robot,
    RuleHome, RunId, SharedTask, TaskDraft, TaskId, Workspace, approvals::LONGEST_TITLE,
    markup::one_line,
};

/// The task that a deed changes.
#[derive(Clone, Copy)]
enum Target {
    Nothing,
    Known(TaskId),
    /// One that an earlier deed would have made.
    New(ProjectId),
}

impl Target {
    fn id(self) -> Option<TaskId> {
        match self {
            Self::Known(id) => Some(id),
            _ => None,
        }
    }
}

type Step = Result<Effect, Failure>;

impl Workspace {
    /// What every deed would do, without doing it.
    pub(super) fn foresee(&self, plan: &RulePlan, subject: RuleSubject) -> Vec<Step> {
        let mut target = first_target(subject);
        let mut steps = Vec::with_capacity(plan.deeds.len());
        for deed in &plan.deeds {
            let step = self.foresee_step(deed, (plan, subject, target));
            if let Ok(Effect::Made { project, .. }) = &step {
                target = Target::New(*project);
            }
            steps.push(step);
        }
        steps
    }

    /// Does every deed that is possible, one after the other.
    pub(super) fn act(&mut self, plan: &RulePlan, subject: RuleSubject) -> Vec<Step> {
        let mut target = first_target(subject);
        let mut steps = Vec::with_capacity(plan.deeds.len());
        for deed in &plan.deeds {
            let mut step = self.foresee_step(deed, (plan, subject, target));
            if let Ok(effect) = &mut step
                && let Err(failure) = self.bring_about(effect, plan, subject)
            {
                step = Err(failure);
            }
            if let Ok(Effect::Made { task: Some(id), .. }) = &step {
                target = Target::Known(*id);
            }
            steps.push(step);
        }
        steps
    }

    fn foresee_step(&self, deed: &Deed, about: (&RulePlan, RuleSubject, Target)) -> Step {
        let (plan, subject, target) = about;
        let words = |text: &str| self.fill_in_words(text, plan, subject, target);
        match deed {
            Deed::Post { chat, text } => {
                if !self.can_post(*chat) {
                    return Err(Failure::ClosedChat);
                }
                Ok(Effect::Posted {
                    chat: *chat,
                    text: words(text),
                    message: None,
                })
            }
            Deed::MakeTask {
                project,
                title,
                owner,
            } => {
                let known = self.project(*project).filter(|it| !it.is_archived);
                let known = known.ok_or(Failure::NoProject)?;
                let owner = known.keeper.unwrap_or(*owner);
                if !self.is_active(owner) || !self.sees_project(owner, *project) {
                    return Err(Failure::NoPerson);
                }
                Ok(Effect::Made {
                    project: *project,
                    title: one_line(&words(title)).into(),
                    owner,
                    task: None,
                })
            }
            Deed::Assign(to) => {
                let task = target.id();
                let can_work = match target {
                    Target::Nothing => return Err(Failure::NoTask),
                    Target::Known(id) => self.can_work_on(id, *to),
                    Target::New(project) => {
                        !self.is_private(project) && self.sees_project(*to, project)
                    }
                };
                if !can_work || !self.is_active(*to) {
                    return Err(Failure::NoPerson);
                }
                let owner = task.and_then(|id| self.task(id)).map(|task| task.owner);
                if owner == Some(*to) {
                    return Err(Failure::AlreadySo);
                }
                Ok(Effect::Assigned { task, to: *to })
            }
            Deed::Status(stage) => self.foresee_status(*stage, target),
            Deed::Tag(tag) => {
                let living = self.living_tags(&[*tag]);
                let tag = *living.first().ok_or(Failure::NoTag)?;
                if matches!(target, Target::Nothing) {
                    return Err(Failure::NoTask);
                }
                let task = target.id();
                let known = task.and_then(|id| self.task(id));
                if known.is_some_and(|it| self.tags_on(it).contains(&tag)) {
                    return Err(Failure::AlreadySo);
                }
                Ok(Effect::Tagged { task, tag })
            }
            Deed::Ask { who, title } => {
                if !self.may_hear(*who, title, plan.home, target) {
                    return Err(Failure::NoPerson);
                }
                Ok(Effect::Asked {
                    who: *who,
                    title: shorten(&one_line(&words(title)), LONGEST_TITLE).into(),
                    id: None,
                })
            }
            Deed::Tell { who, text } => {
                if !self.may_hear(*who, text, plan.home, target) {
                    return Err(Failure::NoPerson);
                }
                Ok(Effect::Told {
                    who: *who,
                    text: words(text),
                })
            }
        }
    }

    /// Whether someone sees what a text for them names. The server has the same
    /// rule.
    fn may_hear(&self, who: MemberId, text: &str, home: RuleHome, target: Target) -> bool {
        let about = match target {
            Target::Nothing => None,
            Target::Known(id) => self.task(id).map(|task| task.project),
            Target::New(project) => Some(project),
        };
        let about = about.filter(|_| has_rule_word(text, &[RuleWord::Task, RuleWord::Owner]));
        let place = match home {
            RuleHome::Project(id) => has_rule_word(text, &[RuleWord::Place]).then_some(id),
            RuleHome::Channel(_) => None,
        };
        let mut named = about.into_iter().chain(place);
        self.is_active(who) && named.all(|project| self.sees_project(who, project))
    }

    fn foresee_status(&self, stage: crate::StageId, target: Target) -> Step {
        let known = target.id().and_then(|id| self.task(id));
        let project = match target {
            Target::Nothing => return Err(Failure::NoTask),
            Target::Known(_) => known.map(|task| task.project),
            Target::New(project) => Some(project),
        };
        let to = self.living_stage(stage);
        let is_ours = self.stage(to).map(|it| it.project) == project;
        if !is_ours || !self.is_stage_live(to) {
            return Err(Failure::NoStage);
        }
        if known.is_some_and(|task| task.stage() == to) {
            return Err(Failure::AlreadySo);
        }
        Ok(Effect::Moved {
            task: target.id(),
            to,
        })
    }

    /// Makes a deed happen, and adds what came of it.
    fn bring_about(
        &mut self,
        effect: &mut Effect,
        plan: &RulePlan,
        subject: RuleSubject,
    ) -> Result<(), Failure> {
        let actor = self.actor();
        let done = |is_done: bool, failure| if is_done { Ok(()) } else { Err(failure) };
        match effect {
            Effect::Posted {
                chat,
                text,
                message,
            } => {
                let path = self.speak(*chat, None, actor, text);
                *message = path.map(|path| path.id);
                done(path.is_some(), Failure::ClosedChat)
            }
            Effect::Made {
                project,
                title,
                owner,
                task,
            } => {
                let draft = TaskDraft {
                    title: title.to_string(),
                    ..TaskDraft::blank(*project, *owner)
                };
                let from = match subject {
                    RuleSubject::Message(path) => self.create_task_from(path.chat, path.id, &draft),
                    _ => None,
                };
                *task = from.or_else(|| self.create_task(&draft));
                if let (Some(id), RuleHome::Channel(chat)) = (*task, plan.home) {
                    self.tell_of_task(chat, id);
                }
                done(task.is_some(), Failure::NoProject)
            }
            Effect::Assigned { task, to } => {
                let is_done = task.is_some_and(|id| self.set_task_owner(id, *to));
                done(is_done, Failure::NoPerson)
            }
            Effect::Moved { task, to } => {
                let is_done = task.is_some_and(|id| self.set_task_stage(id, *to));
                done(is_done, Failure::NoStage)
            }
            Effect::Tagged { task, tag } => {
                let is_done = task.is_some_and(|id| self.set_tagged(id, *tag, true));
                done(is_done, Failure::NoTag)
            }
            Effect::Asked { who, title, id } => {
                let task = match subject {
                    RuleSubject::Task(id) => Some(id),
                    _ => None,
                };
                let draft = ApprovalDraft {
                    kind: ApprovalKind::Other,
                    title: title.to_string(),
                    note: String::new(),
                    files: Vec::new(),
                    approvers: vec![*who],
                    is_in_order: false,
                    task,
                    chat: None,
                };
                *id = self.ask_approval_as(actor, draft);
                done(id.is_some(), Failure::NoPerson)
            }
            // The run is the record. See `tell_others`.
            Effect::Told { .. } => Ok(()),
        }
    }

    /// Adds a line about a new task to the channel that the rule belongs to.
    /// Others learn nothing about a private one.
    fn tell_of_task(&mut self, chat: crate::ConversationId, id: TaskId) {
        if self.is_private_task(id) {
            return;
        }
        if let Some(shared) = self.task(id).map(SharedTask::of) {
            // `None` means that the channel is gone.
            _ = self.tell_by(chat, self.actor(), ChatLine::TaskMade(id, shared));
        }
    }

    /// Puts what a rule has to say to the current member into the inbox.
    /// Colleagues have none in this mock.
    pub(super) fn tell_others(
        &mut self,
        id: RunId,
        rule: &Rule,
        subject: RuleSubject,
        done: &[Step],
    ) {
        let from = Robot::Rule(rule.id).actor();
        let is_for_me =
            |step: &Step| matches!(step, Ok(Effect::Told { who, .. }) if *who == self.me);
        if done.iter().any(is_for_me) {
            let source = InboxSource::Run(rule.id, id);
            self.note_news(InboxReason::Rule, source, from, self.now());
        }
        let task = match subject {
            RuleSubject::Task(id) => Some(id),
            _ => None,
        };
        let mine = done.iter().filter_map(|step| match step {
            Ok(Effect::Assigned { task: Some(id), to }) if *to == self.me => Some(*id),
            Ok(Effect::Made {
                task: Some(id),
                owner,
                ..
            }) if *owner == self.me && Some(*id) != task => Some(*id),
            _ => None,
        });
        let mut mine: Vec<_> = mine.collect();
        mine.dedup();
        for id in mine {
            self.note_news(
                InboxReason::Assigned,
                InboxSource::Task(id),
                from,
                self.now(),
            );
        }
    }

    /// Replaces what stands for something else. What the rule cannot know goes
    /// away.
    fn fill_in_words(
        &self,
        text: &str,
        plan: &RulePlan,
        subject: RuleSubject,
        target: Target,
    ) -> Arc<str> {
        if !text.contains('{') {
            return text.trim().into();
        }
        let task = target.id().and_then(|id| self.task(id));
        let message = match subject {
            RuleSubject::Message(path) => self.message_at(path),
            _ => None,
        };
        let first_name = |id| {
            let member = self.member(id);
            let name = member.map(|member| member.first_name().to_owned());
            name.or_else(|| self.actor_name(id).map(ToString::to_string))
        };
        let person = match subject {
            RuleSubject::Person(_, id) => Some(id),
            _ => message.map(|message| message.author),
        };
        let value = |word| match word {
            RuleWord::Task => task.map(|task| format!("{} {}", task.key, task.title)),
            RuleWord::Owner => task.and_then(|task| first_name(task.owner)),
            RuleWord::Message => message.map(|it| one_line(&it.text())),
            RuleWord::Person => person.and_then(first_name),
            RuleWord::Place => Some(self.rule_place(plan.home).to_string()),
        };
        fill_in(text, value).into()
    }
}

/// Writes down what stands for something else in the words of a rule, also for a
/// server. Nothing stands for what is not known.
pub fn fill_in(text: &str, value: impl Fn(RuleWord) -> Option<String>) -> String {
    const ALL: [RuleWord; 5] = [
        RuleWord::Task,
        RuleWord::Owner,
        RuleWord::Message,
        RuleWord::Person,
        RuleWord::Place,
    ];
    let mut words = String::with_capacity(text.len());
    let mut rest = text.trim();
    // What was filled in is not looked at again: it may hold such a mark.
    while let Some((before, after)) = rest.split_once('{') {
        words.push_str(before);
        let mark = after.split_once('}');
        let known = mark.and_then(|(name, after)| {
            let word = ALL.into_iter().find(|word| word.names().contains(&name))?;
            Some((word, after))
        });
        if let Some((word, after)) = known {
            words.push_str(&value(word).unwrap_or_default());
            rest = after;
        } else {
            words.push('{');
            rest = after;
        }
    }
    words.push_str(rest);
    words
}

/// Whether one of these would be written down by [`fill_in`].
pub fn has_rule_word(text: &str, words: &[RuleWord]) -> bool {
    let is_there = Cell::new(false);
    fill_in(text, |word| {
        is_there.set(is_there.get() || words.contains(&word));
        None
    });
    is_there.get()
}

/// Cuts a text that is too long for its place.
fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let kept: String = text.chars().take(most - 1).collect();
    format!("{}…", kept.trim_end())
}

fn first_target(subject: RuleSubject) -> Target {
    match subject {
        RuleSubject::Task(id) => Target::Known(id),
        _ => Target::Nothing,
    }
}
