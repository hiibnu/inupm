//! What people set up in a project: its statuses, fields, templates, and the
//! views they saved. Each has a name, can be changed, and can come back after
//! it was deleted.

use crate::codec::{Read, Reader, Stored, Writer, stored};
use crate::ids::count;
use std::{fmt::Debug, sync::Arc};

use crate::{
    Approval, Field, Goal, NameProblem, NextTask, Project, ProjectId, SavedView, Stage, TaskId,
    TaskStatus, Template, Workspace,
    fields::FieldTrait,
    goals::GoalTrait,
    ledger::Ledger,
    stages::{Fate, StageEnd, StageTrait, standard_stages},
};

/// Something that people set up.
pub(crate) trait Entry {
    type Id: Copy + Debug + PartialEq;
    /// One thing about it that can change.
    type Trait: Clone + Debug + PartialEq;

    fn id(&self) -> Self::Id;

    /// Which thing a trait is about. Changes of others stay apart from it.
    fn aspect(of: &Self::Trait) -> u64;

    /// Changes one thing and returns what it was.
    fn swap(&mut self, to: Self::Trait) -> Option<Self::Trait>;
}

/// Everything of one kind, also what was deleted, with the changes that can be
/// taken back.
#[derive(Clone, Debug)]
pub(crate) struct Register<T: Entry> {
    pub items: Vec<T>,
    next: u64,
    pub log: Ledger<(T::Id, u64), T::Trait>,
}

impl<T: Entry> Register<T> {
    /// New entries get IDs from `next` on.
    pub fn new(items: Vec<T>, next: u64) -> Self {
        Self {
            items,
            next,
            log: Ledger::default(),
        }
    }

    pub fn get(&self, id: T::Id) -> Option<&T> {
        self.items.iter().find(|item| item.id() == id)
    }

    fn get_mut(&mut self, id: T::Id) -> Option<&mut T> {
        self.items.iter_mut().find(|item| item.id() == id)
    }

    pub fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    /// Changes one thing about an entry and returns the ticket to take it back.
    pub fn change(&mut self, id: T::Id, to: T::Trait) -> Option<usize> {
        let from = self.get_mut(id)?.swap(to.clone())?;
        if from == to {
            return None;
        }
        Some(self.log.note((id, T::aspect(&to)), from, to))
    }

    /// Someone else changed it. Only what can still be taken back here has to
    /// know that, so that an old change does not overwrite a newer one.
    pub fn follow(&mut self, id: T::Id, to: T::Trait) -> bool {
        if self.log.knows((id, T::aspect(&to))) {
            return self.change(id, to).is_some();
        }
        let from = self.get_mut(id).and_then(|it| it.swap(to.clone()));
        from.is_some_and(|from| from != to)
    }

    /// Forgets what was changed about entries that are out of sight by now.
    pub fn forget_absent(&mut self, blank: &T::Trait) {
        let items = &self.items;
        let is_here = |(id, _): (T::Id, u64)| items.iter().any(|it| it.id() == id);
        self.log.blur(is_here, blank);
    }

    /// The entry that a change was about.
    pub fn origin(&self, ticket: usize) -> Option<&T> {
        self.origin_aspect(ticket).map(|it| it.0)
    }

    /// The entry that a change was about, and which thing of it.
    pub fn origin_aspect(&self, ticket: usize) -> Option<(&T, u64)> {
        let ((id, aspect), _) = self.log.origin(ticket)?;
        Some((self.get(id)?, aspect))
    }

    /// Takes a change back, once and in any order.
    pub fn undo(&mut self, ticket: usize) -> Option<T::Id> {
        self.undo_aspect(ticket).map(|of| of.0)
    }

    /// The same, and tells which thing went back too.
    pub fn undo_aspect(&mut self, ticket: usize) -> Option<(T::Id, u64)> {
        let of = self.log.undo(ticket)?;
        if let Some(to) = self.log.outcome(of) {
            self.get_mut(of.0)?.swap(to);
        }
        Some(of)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Setup {
    /// Those of one project in the order people gave them.
    pub stages: Register<Stage>,
    pub stage_ends: Vec<StageEnd>,
    pub fields: Register<Field>,
    pub views: Register<SavedView>,
    pub templates: Register<Template>,
    pub goals: Register<Goal>,
    pub approvals: Register<Approval>,
    /// Every task that followed a finished one, the newest last.
    pub repeats: Vec<NextTask>,
}

impl Setup {
    pub fn new(projects: &[Project]) -> Self {
        const FIRST_NEW: u64 = 1_000_000;
        let stages = projects.iter().flat_map(|it| standard_stages(it.id));
        Self {
            stages: Register::new(stages.collect(), FIRST_NEW),
            stage_ends: Vec::new(),
            fields: Register::new(Vec::new(), 1),
            views: Register::new(Vec::new(), 1),
            templates: Register::new(Vec::new(), 1),
            goals: Register::new(Vec::new(), 1),
            approvals: Register::new(Vec::new(), 1),
            repeats: Vec::new(),
        }
    }
}

/// A change of something that was set up. [`Workspace::undo_setup`] takes it
/// back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupChange {
    Stage(usize),
    Field(usize),
    View(usize),
    Template(usize),
    Goal(usize),
    Approval(usize),
    Rule(usize),
    App(usize),
}

impl Workspace {
    /// The names of statuses, fields, and goals that a server does not show any
    /// more.
    pub(crate) fn forget_setup(&mut self) {
        let setup = &mut self.setup;
        setup.stages.forget_absent(&StageTrait::Fate(Fate::Live));
        setup.fields.forget_absent(&FieldTrait::IsGone(false));
        let blank = crate::templates::TemplateTrait::IsGone(false);
        setup.templates.forget_absent(&blank);
        setup.goals.forget_absent(&GoalTrait::IsGone(false));
        let rules = &mut self.robots.rules;
        rules.forget_absent(&crate::automation::RuleTrait::IsGone(false));
    }

    /// Takes a change back, once and in any order. What finds its name taken
    /// when it returns gets a number after it. Nothing changes in an archived
    /// project.
    pub fn undo_setup(&mut self, change: SetupChange) -> bool {
        self.undo_setup_called(change, &|_| String::new())
    }

    /// The same where people see what a status without a name is called.
    pub fn undo_setup_called(
        &mut self,
        change: SetupChange,
        standard: &dyn Fn(TaskStatus) -> String,
    ) -> bool {
        if self.setup_of(change).is_some_and(|it| self.is_put_away(it)) {
            return false;
        }
        match change {
            SetupChange::Stage(ticket) => self.undo_stage(ticket, standard),
            SetupChange::Field(ticket) => self.undo_field(ticket),
            SetupChange::View(ticket) => self.undo_view(ticket),
            SetupChange::Approval(ticket) => self.undo_approval(ticket),
            SetupChange::Rule(ticket) => self.undo_rule(ticket),
            SetupChange::App(ticket) => self.undo_app(ticket),
            SetupChange::Goal(ticket) => self.undo_goal(ticket),
            SetupChange::Template(ticket) => self.undo_template(ticket),
        }
    }

    /// The project whose statuses, fields, templates, or rules a change was
    /// about. A rule that was deleted always comes back.
    fn setup_of(&self, change: SetupChange) -> Option<ProjectId> {
        let setup = &self.setup;
        match change {
            SetupChange::Stage(ticket) => setup.stages.origin(ticket).map(|it| it.project),
            SetupChange::Field(ticket) => setup.fields.origin(ticket).map(|it| it.project),
            SetupChange::Template(ticket) => setup.templates.origin(ticket).map(|it| it.project),
            SetupChange::Rule(ticket) => self.project_of_rule_change(ticket),
            _ => None,
        }
    }

    /// Brings a task that returns in line with what changed meanwhile.
    pub(crate) fn settle_setup(&mut self, id: TaskId) {
        self.settle_stage(id);
    }
}

/// One line that is neither blank nor too long, in characters.
pub(crate) fn check_name(typed: &str, longest: usize) -> Result<String, NameProblem> {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(NameProblem::Missing);
    }
    if name.chars().count() > longest {
        return Err(NameProblem::TooLong);
    }
    Ok(name)
}

/// The same for a name that others have too.
pub(crate) fn check_free_name<'a>(
    typed: &str,
    longest: usize,
    mut others: impl Iterator<Item = &'a str>,
) -> Result<String, NameProblem> {
    let name = check_name(typed, longest)?;
    let key = name.to_lowercase();
    if others.any(|other| other.to_lowercase() == key) {
        return Err(NameProblem::Taken);
    }
    Ok(name)
}

/// Another name for something that returns while others have its name. `None` if
/// it can keep its own. The server names things the same way.
pub fn numbered_name(name: &str, longest: usize, others: &[String]) -> Option<Arc<str>> {
    let others: Vec<_> = others.iter().map(|other| other.to_lowercase()).collect();
    let is_taken = |name: &str| others.contains(&name.to_lowercase());
    if !is_taken(name) {
        return None;
    }
    let numbered = (2..).map(|number| {
        let end = format!(" {number}");
        let start: String = name.chars().take(longest - end.len()).collect();
        format!("{}{end}", start.trim_end())
    });
    let mut free = numbered.take(others.len() + 1);
    free.find(|name| !is_taken(name)).map(Into::into)
}

stored! {
    struct Setup { stages, stage_ends, fields, views, templates, goals, approvals, repeats }
}

impl<T> Stored for Register<T>
where
    T: Entry<Id: Stored, Trait: Stored> + Stored,
{
    fn write(&self, out: &mut Writer) {
        let Self { items, next, log } = self;
        items.write(out);
        next.write(out);
        log.write(out);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        Ok(Self {
            items: Vec::read(from)?,
            next: count(from)?,
            log: Ledger::read(from)?,
        })
    }
}
