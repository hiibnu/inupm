//! Rules that a server runs: what it will make of a command, which commands say
//! what this person changed, how the screen shows them, and who did something if
//! a rule did. Sections 100 to 105 of `backend/docs/ARCHITECTURE.md`.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    ByRule, Command, MinuteOfDay, Record, RecordKey, RuleCondition, RuleDeed, RuleHome, RuleId,
    RulePlan, RuleTrigger, RunFailure, RunOutcome, RunStep, RunSubject, Timestamp,
};

use super::{
    Replica, UnsentPlace,
    bin::Bin,
    convert,
    diff::Diff,
    queue::{Entry, Unsent},
    view::View,
    write::put_text,
};
use crate::{
    Condition, Deed, Effect, Failure, MessagePath, Moment, Outcome, Permission, Rule, RuleSubject,
    Run, Trigger, Weekdays, Workspace,
    automation::{self, RuleTrait},
    goals::Loaded,
};

/// Also those that this version cannot show, so that they come to light with
/// the next one. Those that nobody changed are shared between the copy, the
/// view, and the screen, so that they can be told apart quickly.
pub(super) type Rules = BTreeMap<RuleId, Arc<wire::Rule>>;

// What a plan names

/// Something in a plan that the queue can make first, or that can become
/// another one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Name {
    Chat(wire::ConversationId),
    Project(wire::ProjectId),
    Stage(wire::StageId),
    Tag(wire::TagId),
}

pub(super) fn plan_of(command: &Command) -> Option<&RulePlan> {
    match command {
        Command::CreateRule { plan, .. } | Command::ChangeRule { plan, .. } => Some(plan),
        _ => None,
    }
}

pub(super) fn names_in(command: &Command) -> Vec<Name> {
    let mut names = Vec::new();
    if let Some(plan) = plan_of(command) {
        turn_names(&mut plan.clone(), &mut |name| {
            names.push(name);
            name
        });
    }
    names
}

/// The conversations that a plan names.
pub(super) fn chats_in(command: &Command) -> Vec<wire::ConversationId> {
    let names = names_in(command).into_iter();
    let chats = names.filter_map(|it| match it {
        Name::Chat(id) => Some(id),
        _ => None,
    });
    chats.collect()
}

/// Lets a command mean something else. Tells whether that changed it.
pub(super) fn turn_name(command: &mut Command, from: Name, to: Name) -> bool {
    let (Command::CreateRule { plan, .. } | Command::ChangeRule { plan, .. }) = command else {
        return false;
    };
    let mut is_changed = false;
    turn_names(plan, &mut |name| {
        let is_meant = name == from;
        is_changed |= is_meant;
        if is_meant { to } else { name }
    });
    is_changed
}

/// Every name stays one of its kind.
fn turn_names(plan: &mut RulePlan, turn: &mut impl FnMut(Name) -> Name) {
    let chat = |id: &mut wire::ConversationId, turn: &mut dyn FnMut(Name) -> Name| {
        if let Name::Chat(to) = turn(Name::Chat(*id)) {
            *id = to;
        }
    };
    let project = |id: &mut wire::ProjectId, turn: &mut dyn FnMut(Name) -> Name| {
        if let Name::Project(to) = turn(Name::Project(*id)) {
            *id = to;
        }
    };
    let stage = |id: &mut wire::StageId, turn: &mut dyn FnMut(Name) -> Name| {
        if let Name::Stage(to) = turn(Name::Stage(*id)) {
            *id = to;
        }
    };
    let tag = |id: &mut wire::TagId, turn: &mut dyn FnMut(Name) -> Name| {
        if let Name::Tag(to) = turn(Name::Tag(*id)) {
            *id = to;
        }
    };
    match &mut plan.home {
        RuleHome::Channel { conversation } => chat(conversation, turn),
        RuleHome::Project { project: id } => project(id, turn),
        RuleHome::Unknown => {}
    }
    match &mut plan.trigger {
        RuleTrigger::Stage { stage: id } => stage(id, turn),
        RuleTrigger::Tagged { tag: id } => tag(id, turn),
        _ => {}
    }
    for condition in &mut plan.conditions {
        if let RuleCondition::Tag { tag: id } = condition {
            tag(id, turn);
        }
    }
    for deed in &mut plan.deeds {
        match deed {
            RuleDeed::Post { conversation, .. } => chat(conversation, turn),
            RuleDeed::MakeTask { project: id, .. } => project(id, turn),
            RuleDeed::SetStage { stage: id } => stage(id, turn),
            RuleDeed::AddTag { tag: id } => tag(id, turn),
            _ => {}
        }
    }
}

// Commands

impl View {
    fn may_make_rules(&self) -> bool {
        let me = self.members.iter().find(|it| it.id.get() == self.me.0);
        me.is_some_and(|it| convert::access(it.access).may(Permission::MakeRules))
    }

    fn sees_rules_in(&self, home: RuleHome) -> bool {
        match home {
            RuleHome::Channel { conversation } => self.chats.contains_key(&conversation.into()),
            RuleHome::Project { project } => self.projects.contains_key(&project.into()),
            RuleHome::Unknown => false,
        }
    }

    fn may_save_rules_in(&self, home: RuleHome) -> bool {
        self.may_make_rules()
            && match home {
                RuleHome::Channel { conversation } => {
                    let chat = self.chats.get(&conversation.into());
                    chat.is_some_and(|it| it.has(self.me) && !it.about.is_archived)
                }
                RuleHome::Project { project } => {
                    let project = self.projects.get(&project.into());
                    project.is_some_and(|it| !it.is_archived && !it.is_private)
                }
                RuleHome::Unknown => false,
            }
    }

    fn change_rule(&mut self, id: RuleId, change: impl FnOnce(&mut wire::Rule)) {
        if let Some(rule) = Arc::make_mut(&mut self.rules).get_mut(&id) {
            change(Arc::make_mut(rule));
        }
    }

    pub(super) fn apply_rule(&mut self, command: &Command, made: Timestamp, bin: &Bin) -> bool {
        match command {
            Command::CreateRule { id, plan } => {
                // The delivery can come before the answer.
                let is_known = self.rules.contains_key(id) || self.gone_rules.contains_key(id);
                let by = self.me.on_wire().filter(|_| !is_known);
                if let Some(by) = by.filter(|_| self.may_save_rules_in(plan.home)) {
                    let rule = wire::Rule {
                        id: *id,
                        plan: plan.clone(),
                        by,
                        at: made,
                        runs_as: by,
                        is_on: true,
                        last_run: None,
                    };
                    Arc::make_mut(&mut self.rules).insert(*id, Arc::new(rule));
                }
            }
            Command::ChangeRule { rule, plan } => {
                let home = self.rules.get(rule).map(|it| it.plan.home);
                let may_save = home.is_some_and(|it| self.may_save_rules_in(it))
                    && self.may_save_rules_in(plan.home);
                if let Some(me) = self.me.on_wire().filter(|_| may_save) {
                    self.change_rule(*rule, |it| {
                        it.plan.clone_from(plan);
                        it.runs_as = me;
                    });
                }
            }
            Command::SwitchRule { rule, is_on } => {
                let known = self.rules.get(rule).filter(|it| it.is_on != *is_on);
                if known.is_some_and(|it| self.may_save_rules_in(it.plan.home)) {
                    self.change_rule(*rule, |it| it.is_on = *is_on);
                }
            }
            Command::DeleteRule { rule } => {
                if self.may_make_rules()
                    && let Some(gone) = Arc::make_mut(&mut self.rules).remove(rule)
                {
                    self.gone_rules.insert(*rule, gone);
                }
            }
            Command::RestoreRule { rule } => {
                let gone = self.gone_rules.get(rule).cloned();
                let gone = gone.or_else(|| Some(Arc::new(bin.rule(*rule)?.clone())));
                let gone = gone.filter(|it| self.may_save_rules_in(it.plan.home));
                if let Some(gone) = gone.filter(|_| !self.rules.contains_key(rule)) {
                    self.gone_rules.remove(rule);
                    Arc::make_mut(&mut self.rules).insert(*rule, gone);
                }
            }
            _ => return false,
        }
        true
    }
}

// What this person changed

impl Diff<'_> {
    /// Must come after everything that a plan can name.
    pub(super) fn rules(&mut self, screen: &Workspace) {
        for shown in &screen.robots.rules.items {
            let Some(id) = shown.id.on_wire() else {
                continue;
            };
            let known = self.view.rules.get(&id);
            if known.is_some_and(|it| shown.loaded.is_from(it, screen.utc_offset)) {
                continue;
            }
            match (known.is_some(), shown.is_gone) {
                (false, true) => continue,
                (true, true) => {
                    self.push(Command::DeleteRule { rule: id });
                    continue;
                }
                (true, false) => {}
                (false, false) => {
                    let is_gone = self.view.gone_rules.contains_key(&id);
                    if is_gone || self.bin.holds(RecordKey::Rule { id }) {
                        self.push(Command::RestoreRule { rule: id });
                    } else if let Some(mut plan) = wire_plan(&shown.plan) {
                        self.name_tags(screen, &mut plan);
                        self.push(Command::CreateRule { id, plan });
                    }
                }
            }
            self.changed_rule(screen, shown, id);
        }
    }

    /// Makes the tags of a plan that nobody else has yet, and names those that
    /// became another one as they are called now.
    fn name_tags(&mut self, screen: &Workspace, plan: &mut RulePlan) {
        turn_names(plan, &mut |name| match name {
            Name::Tag(id) => Name::Tag(self.known_tag(screen, id.into(), None).unwrap_or(id)),
            name => name,
        });
    }

    fn changed_rule(&mut self, screen: &Workspace, shown: &Rule, id: RuleId) {
        // Of one that only the server can bring back, nobody knows what it says.
        let Some(known) = self.view.rules.get(&id).map(Arc::clone) else {
            return;
        };
        let me = self.view.me;
        let is_taken = shown.runs_as == me && known.runs_as.get() != me.0;
        if let Some(mut plan) = wire_plan(&shown.plan).filter(|it| is_taken || *it != known.plan) {
            if plan != known.plan {
                self.name_tags(screen, &mut plan);
            }
            if is_taken || plan != known.plan {
                self.push(Command::ChangeRule { rule: id, plan });
            }
        }
        if shown.is_on != known.is_on {
            self.push(Command::SwitchRule {
                rule: id,
                is_on: shown.is_on,
            });
        }
    }
}

/// Nothing if it names what no server can know.
fn wire_plan(of: &crate::RulePlan) -> Option<RulePlan> {
    let conditions = of.conditions.iter().map(|it| {
        Some(match it {
            Condition::Owner(id) => RuleCondition::Owner {
                member: id.on_wire()?,
            },
            Condition::Priority(priority) => RuleCondition::Priority {
                priority: convert::wire_priority(*priority),
            },
            Condition::Tag(tag) => RuleCondition::Tag {
                tag: tag.on_wire()?,
            },
            Condition::Author(id) => RuleCondition::Author {
                member: id.on_wire()?,
            },
        })
    });
    Some(RulePlan {
        name: of.name.to_string(),
        home: match of.home {
            crate::RuleHome::Channel(chat) => RuleHome::Channel {
                conversation: chat.on_wire()?,
            },
            crate::RuleHome::Project(project) => RuleHome::Project {
                project: project.on_wire()?,
            },
        },
        trigger: match &of.trigger {
            Trigger::Created => RuleTrigger::Created,
            Trigger::Status(stage) => RuleTrigger::Stage {
                stage: stage.on_wire()?,
            },
            Trigger::Late => RuleTrigger::Late,
            Trigger::Tagged(tag) => RuleTrigger::Tagged {
                tag: tag.on_wire()?,
            },
            Trigger::Words(words) => RuleTrigger::Words {
                words: words.iter().map(ToString::to_string).collect(),
            },
            Trigger::Joined => RuleTrigger::Joined,
            Trigger::Time { days, minute } => RuleTrigger::Time {
                days: days.iter().fold(0, |days, day| days | 1 << day),
                minute: MinuteOfDay::new(u16::try_from(*minute).ok()?)?,
            },
        },
        conditions: conditions.collect::<Option<_>>()?,
        deeds: of.deeds.iter().map(wire_deed).collect::<Option<_>>()?,
    })
}

fn wire_deed(of: &Deed) -> Option<RuleDeed> {
    Some(match of {
        Deed::Post { chat, text } => RuleDeed::Post {
            conversation: chat.on_wire()?,
            text: text.clone(),
        },
        Deed::MakeTask {
            project,
            title,
            owner,
        } => RuleDeed::MakeTask {
            project: project.on_wire()?,
            title: title.clone(),
            owner: owner.on_wire()?,
        },
        Deed::Assign(id) => RuleDeed::Assign {
            member: id.on_wire()?,
        },
        Deed::Status(stage) => RuleDeed::SetStage {
            stage: stage.on_wire()?,
        },
        Deed::Tag(tag) => RuleDeed::AddTag {
            tag: tag.on_wire()?,
        },
        Deed::Ask { who, title } => RuleDeed::Ask {
            member: who.on_wire()?,
            title: title.clone(),
        },
        Deed::Tell { who, text } => RuleDeed::Tell {
            member: who.on_wire()?,
            text: text.clone(),
        },
    })
}

// The screen

/// Whether this version understands all of it. One that it does not is left out
/// of the screen, so nobody can overwrite it with less.
fn is_understood(plan: &RulePlan) -> bool {
    let has_days = match plan.trigger {
        RuleTrigger::Unknown => false,
        RuleTrigger::Time { days, .. } => days & 0x7f != 0,
        _ => true,
    };
    has_days
        && plan.home != RuleHome::Unknown
        && !plan.deeds.contains(&RuleDeed::Unknown)
        && plan.conditions.iter().all(|it| match it {
            RuleCondition::Unknown => false,
            RuleCondition::Priority { priority } => *priority != wire::Priority::Unknown,
            _ => true,
        })
}

/// Whether a server would take it, apart from what it names.
pub(super) fn is_sound(plan: &RulePlan) -> bool {
    is_understood(plan) && shown_plan(plan).is_some_and(|it| automation::tidy(&it).is_ok())
}

fn shown_plan(of: &RulePlan) -> Option<crate::RulePlan> {
    let conditions = of.conditions.iter().map(|it| {
        Some(match it {
            RuleCondition::Owner { member } => Condition::Owner((*member).into()),
            RuleCondition::Priority { priority } => {
                Condition::Priority(convert::priority(*priority))
            }
            RuleCondition::Tag { tag } => Condition::Tag((*tag).into()),
            RuleCondition::Author { member } => Condition::Author((*member).into()),
            RuleCondition::Unknown => return None,
        })
    });
    let deeds = of.deeds.iter().map(|it| {
        Some(match it {
            RuleDeed::Post { conversation, text } => Deed::Post {
                chat: (*conversation).into(),
                text: text.clone(),
            },
            RuleDeed::MakeTask {
                project,
                title,
                owner,
            } => Deed::MakeTask {
                project: (*project).into(),
                title: title.clone(),
                owner: (*owner).into(),
            },
            RuleDeed::Assign { member } => Deed::Assign((*member).into()),
            RuleDeed::SetStage { stage } => Deed::Status((*stage).into()),
            RuleDeed::AddTag { tag } => Deed::Tag((*tag).into()),
            RuleDeed::Ask { member, title } => Deed::Ask {
                who: (*member).into(),
                title: title.clone(),
            },
            RuleDeed::Tell { member, text } => Deed::Tell {
                who: (*member).into(),
                text: text.clone(),
            },
            RuleDeed::Unknown => return None,
        })
    });
    Some(crate::RulePlan {
        name: of.name.as_str().into(),
        home: match of.home {
            RuleHome::Channel { conversation } => crate::RuleHome::Channel(conversation.into()),
            RuleHome::Project { project } => crate::RuleHome::Project(project.into()),
            RuleHome::Unknown => return None,
        },
        trigger: match &of.trigger {
            RuleTrigger::Created => Trigger::Created,
            RuleTrigger::Stage { stage } => Trigger::Status((*stage).into()),
            RuleTrigger::Late => Trigger::Late,
            RuleTrigger::Tagged { tag } => Trigger::Tagged((*tag).into()),
            RuleTrigger::Words { words } => {
                Trigger::Words(words.iter().map(|it| it.as_str().into()).collect())
            }
            RuleTrigger::Joined => Trigger::Joined,
            RuleTrigger::Time { days, minute } => Trigger::Time {
                days: Weekdays::new((0..7).filter(|day| days & 1 << day != 0))?,
                minute: minute.get().into(),
            },
            RuleTrigger::Unknown => return None,
        },
        conditions: conditions.collect::<Option<_>>()?,
        deeds: deeds.collect::<Option<_>>()?,
    })
}

/// One that is the same as before is not looked into. What this person deleted
/// stays as long as they see its home, so that they can take that back.
pub(super) fn write_rules(screen: &mut Workspace, view: &View) -> bool {
    let utc_offset = screen.utc_offset;
    let wanted = view.rules.iter().filter(|(_, it)| is_understood(&it.plan));
    let keeps = |it: &Rule| {
        let home = wire_home(it.plan.home);
        it.is_gone && view.may_make_rules() && home.is_some_and(|it| view.sees_rules_in(it))
    };
    let items = &screen.robots.rules.items;
    let mut shown = items.iter().filter(|it| !it.is_gone);
    let is_right = wanted.clone().all(|(id, known)| {
        let shown = shown.next();
        shown.is_some_and(|it| it.id == (*id).into() && it.loaded.is_from(known, utc_offset))
    });
    if is_right && shown.next().is_none() && items.iter().all(|it| !it.is_gone || keeps(it)) {
        return false;
    }
    let living = |rules: &[Rule]| -> Vec<crate::RuleId> {
        let living = rules.iter().filter(|it| !it.is_gone);
        living.map(|it| it.id).collect()
    };
    let before = living(items);
    let items = screen.robots.rules.items.drain(..);
    let mut old: BTreeMap<_, _> = items.map(|it| (it.id, it)).collect();
    let mut is_changed = false;
    for (id, known) in wanted {
        let id = (*id).into();
        let shown = old.remove(&id);
        if let Some(shown) = shown {
            let is_same = shown.loaded.is_from(known, utc_offset);
            screen.robots.rules.items.push(shown);
            if is_same {
                continue;
            }
            is_changed |= follow_rule(screen, id, known);
        } else if let Some(plan) = shown_plan(&known.plan) {
            let at = Moment::of(known.at, utc_offset);
            screen.robots.rules.items.push(Rule {
                id,
                plan,
                by: known.by.into(),
                at,
                runs_as: known.runs_as.into(),
                is_on: known.is_on,
                last_run: known.last_run.map(Into::into),
                is_gone: false,
                since: at,
                loaded: Loaded(Some((Arc::clone(known), utc_offset))),
            });
        }
    }
    let (gone, lost): (Vec<_>, Vec<_>) = old.into_values().partition(keeps);
    screen.robots.rules.items.extend(gone);
    if !lost.is_empty() {
        // Nobody here hears what others change until one of them returns.
        let rules = &mut screen.robots.rules;
        rules.forget_absent(&RuleTrait::IsGone(false));
    }
    is_changed || living(&screen.robots.rules.items) != before
}

fn wire_home(home: crate::RuleHome) -> Option<RuleHome> {
    Some(match home {
        crate::RuleHome::Channel(id) => RuleHome::Channel {
            conversation: id.on_wire()?,
        },
        crate::RuleHome::Project(id) => RuleHome::Project {
            project: id.on_wire()?,
        },
    })
}

/// Somebody else may have changed a rule that this person can still take
/// something back about.
fn follow_rule(screen: &mut Workspace, id: crate::RuleId, known: &Arc<wire::Rule>) -> bool {
    let utc_offset = screen.utc_offset;
    let Some(plan) = shown_plan(&known.plan) else {
        return false;
    };
    let rules = &mut screen.robots.rules;
    let mut is_changed = rules.follow(id, RuleTrait::IsGone(false));
    is_changed |= rules.follow(id, RuleTrait::IsOn(known.is_on));
    is_changed |= rules.follow(id, RuleTrait::Plan(plan));
    let Some(shown) = rules.items.last_mut() else {
        return is_changed;
    };
    let about = (
        known.by.into(),
        Moment::of(known.at, utc_offset),
        known.runs_as.into(),
        known.last_run.map(Into::into),
    );
    is_changed |= (shown.by, shown.at, shown.runs_as, shown.last_run) != about;
    (shown.by, shown.at, shown.runs_as, shown.last_run) = about;
    shown.loaded = Loaded(Some((Arc::clone(known), utc_offset)));
    is_changed
}

// What rules did

/// Nothing if this version does not know what set it off.
pub(super) fn subject(of: RunSubject, utc_offset: i64) -> Option<RuleSubject> {
    Some(match of {
        RunSubject::Task { task } => RuleSubject::Task(task.into()),
        RunSubject::Message {
            conversation,
            message,
            thread,
        } => RuleSubject::Message(MessagePath {
            chat: conversation.into(),
            parent: thread.map(Into::into),
            id: message.into(),
        }),
        RunSubject::Person {
            conversation,
            member,
        } => RuleSubject::Person(conversation.into(), member.into()),
        RunSubject::Clock { at } => RuleSubject::Clock(Moment::of(at, utc_offset)),
        RunSubject::Unknown => return None,
    })
}

/// Nothing for one that this version cannot tell.
pub(super) fn run(of: &wire::RuleRun, utc_offset: i64) -> Option<Run> {
    Some(Run {
        id: of.id.into(),
        rule: of.rule.into(),
        at: Moment::of(of.at, utc_offset),
        subject: subject(of.subject, utc_offset)?,
        outcome: match &of.outcome {
            RunOutcome::Did { steps } => Outcome::Did(steps.iter().map(step).collect()),
            RunOutcome::Stopped => Outcome::Stopped,
            RunOutcome::Unknown => return None,
        },
    })
}

fn step(of: &RunStep) -> Result<Effect, Failure> {
    Ok(match of {
        RunStep::Posted {
            conversation,
            text,
            message,
        } => Effect::Posted {
            chat: (*conversation).into(),
            text: text.as_str().into(),
            message: Some((*message).into()),
        },
        RunStep::Made {
            project,
            title,
            owner,
            task,
        } => Effect::Made {
            project: (*project).into(),
            title: title.as_str().into(),
            owner: (*owner).into(),
            task: Some((*task).into()),
        },
        RunStep::Assigned { task, to } => Effect::Assigned {
            task: Some((*task).into()),
            to: (*to).into(),
        },
        RunStep::Moved { task, to } => Effect::Moved {
            task: Some((*task).into()),
            to: (*to).into(),
        },
        RunStep::Tagged { task, tag } => Effect::Tagged {
            task: Some((*task).into()),
            tag: (*tag).into(),
        },
        RunStep::Asked {
            member,
            title,
            approval,
        } => Effect::Asked {
            who: (*member).into(),
            title: title.as_str().into(),
            id: Some((*approval).into()),
        },
        RunStep::Told { member, text } => Effect::Told {
            who: (*member).into(),
            text: text.as_str().into(),
        },
        RunStep::Failed { why } => {
            return Err(match why {
                RunFailure::ClosedChat => Failure::ClosedChat,
                RunFailure::NoProject => Failure::NoProject,
                RunFailure::NoPerson => Failure::NoPerson,
                RunFailure::NoTask => Failure::NoTask,
                RunFailure::NoStage => Failure::NoStage,
                RunFailure::NoTag => Failure::NoTag,
                RunFailure::AlreadySo => Failure::AlreadySo,
                RunFailure::Other => Failure::Other,
            });
        }
        RunStep::Unknown => return Err(Failure::Other),
    })
}

// What they are called

/// The names of rules that came and are not on the screen yet.
#[derive(Clone, Debug, Default)]
pub(super) struct Called(HashMap<RuleId, Heard>);

#[derive(Clone, Debug)]
struct Heard {
    name: Arc<str>,
    /// Something says that the rule did it. Otherwise only the rule itself came,
    /// whose name nobody needs once it is out of sight.
    is_said: bool,
}

impl Called {
    /// What came last counts.
    pub fn learn<'a>(&mut self, records: impl IntoIterator<Item = &'a Record>) {
        for record in records {
            match record {
                Record::Message(it) => named_in(it).for_each(|it| self.hear(it)),
                Record::Approval(it) => it.rule.iter().for_each(|it| self.hear(it)),
                Record::InboxItem(it) => it.rule.iter().for_each(|it| self.hear(it)),
                Record::Rule(it) => self.note(it.id, &it.plan.name, false),
                _ => {}
            }
        }
    }

    pub fn hear(&mut self, by: &ByRule) {
        self.note(by.id, &by.name, true);
    }

    fn note(&mut self, id: RuleId, name: &str, is_said: bool) {
        let known = self.0.entry(id).or_insert_with(|| Heard {
            name: name.into(),
            is_said,
        });
        known.is_said |= is_said;
        put_text(&mut known.name, name);
    }

    pub fn show(&mut self, screen: &mut Workspace) -> bool {
        let names = &mut screen.robots.names;
        let mut is_changed = false;
        for (id, new) in self.0.drain() {
            let known = names.get(&id.into());
            let is_known = known.is_some_and(|it| *it == new.name);
            if !is_known && (new.is_said || known.is_some()) {
                names.insert(id.into(), new.name);
                is_changed = true;
            }
        }
        is_changed
    }
}

/// Whoever wrote a message and the one that it quotes, as far as it was a rule.
pub(crate) fn named_in(message: &wire::Message) -> impl Iterator<Item = &ByRule> {
    let quoted = message.quote.iter().filter_map(|it| it.rule.as_ref());
    message.rule.iter().chain(quoted)
}

impl Replica {
    /// Every rule that something here names, as it was called then.
    fn called(&self) -> Called {
        let mut called = Called::default();
        let chats = self.base.chats.values();
        let messages = chats.flat_map(|it| it.messages.values());
        let said = messages.flat_map(|it| named_in(it));
        let approvals = self.base.personal.approvals.values();
        let said = said.chain(approvals.filter_map(|it| it.rule.as_ref()));
        let items = self.base.inbox.items.values();
        let said = said.chain(items.filter_map(|it| it.rule.as_ref()));
        said.for_each(|it| called.hear(it));
        for rule in self.base.rules.values() {
            called.note(rule.id, &rule.plan.name, false);
        }
        called
    }

    /// What the screen heard itself is newer than what the copy holds.
    pub(super) fn call_rules(&self, screen: &mut Workspace) {
        let names = &mut screen.robots.names;
        let called = self.called().0.into_iter();
        for (id, new) in called.filter(|it| it.1.is_said) {
            names.entry(id.into()).or_insert(new.name);
        }
    }

    /// Forgets the names that nothing in sight says any more.
    pub(super) fn forget_rules(&self, screen: &mut Workspace) {
        let called = self.called();
        let is_said = |id: RuleId| called.0.get(&id).is_some_and(|it| it.is_said);
        let names = &mut screen.robots.names;
        names.retain(|id, _| id.on_wire().is_some_and(is_said));
    }
}

// Words that were not taken

impl Replica {
    /// The name and the texts of the last plan for a rule that the server did
    /// not take, without what it has or what still waits.
    pub(super) fn words_about_rules(&self, removed: &[Entry]) -> Vec<Unsent> {
        let waiting = self.queue.iter().flat_map(|it| &it.batch.commands);
        let waiting: Vec<_> = waiting.filter_map(saved_plan).collect();
        let mut words: Vec<Unsent> = Vec::new();
        for entry in removed {
            for (rule, plan) in entry.batch.commands.iter().filter_map(saved_plan) {
                let place = UnsentPlace::Rule { rule };
                words.retain(|it| it.place != place);
                let known = self.base.rules.get(&rule).map(|it| &it.plan);
                let others = waiting.iter().filter(|it| it.0 == rule).map(|it| it.1);
                let others: Vec<_> = others.chain(known).collect();
                for text in texts_of(plan) {
                    let has = |it: &&RulePlan| texts_of(it).any(|it| it == text);
                    if !others.iter().any(has) {
                        words.push(Unsent {
                            at: entry.made,
                            place,
                            text: text.to_owned(),
                            files: Vec::new(),
                        });
                    }
                }
            }
        }
        words
    }
}

pub(super) fn saved_plan(command: &Command) -> Option<(RuleId, &RulePlan)> {
    match command {
        Command::CreateRule { id, plan } => Some((*id, plan)),
        Command::ChangeRule { rule, plan } => Some((*rule, plan)),
        _ => None,
    }
}

fn texts_of(plan: &RulePlan) -> impl Iterator<Item = &str> {
    let deeds = plan.deeds.iter().filter_map(|it| match it {
        RuleDeed::Post { text, .. } | RuleDeed::Tell { text, .. } => Some(text.as_str()),
        RuleDeed::MakeTask { title, .. } | RuleDeed::Ask { title, .. } => Some(title.as_str()),
        _ => None,
    });
    std::iter::once(plan.name.as_str()).chain(deeds)
}
