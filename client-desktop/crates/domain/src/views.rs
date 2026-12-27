//! What a page of tasks looks like, and the looks that people keep under a
//! name.

use crate::clock::MOST_DAYS;
use crate::codec::{from_line, stored, to_line};
use std::sync::Arc;

use crate::{
    ConversationId, FieldId, FieldValue, MemberId, Moment, NameProblem, Priority, ProjectId,
    SetupChange, StageId, TagId, Task, TaskStatus, ViewId, Workspace,
    overview::is_in_week,
    setup::{Entry, check_free_name, numbered_name},
};

/// In characters. It has to fit next to the title of a page.
pub(crate) const LONGEST_NAME: usize = 32;

/// What a page covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Mine,
    Project(ProjectId),
    /// Tasks that a channel is about, of its project or not.
    Channel(ConversationId),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    List,
    Board,
    Calendar,
    Timeline,
    /// How a project is doing. It shows all of its tasks, whatever the filter
    /// is.
    Overview,
}

impl Layout {
    /// Whether it puts tasks in an order and under headings that people choose.
    pub fn has_order(self) -> bool {
        matches!(self, Self::List | Self::Board | Self::Timeline)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Manual,
    Due,
    Priority,
}

impl Sort {
    pub const ALL: [Self; 3] = [Self::Manual, Self::Due, Self::Priority];

    /// How a page is sorted until someone chooses. Your own tasks come from
    /// many projects, so their dates say more than their places there.
    pub fn first(scope: Scope) -> Self {
        match scope {
            Scope::Mine | Scope::Channel(_) => Self::Due,
            Scope::Project(_) => Self::Manual,
        }
    }
}

/// What the headings of the list and the columns of the board are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grouping {
    Status,
    Owner,
    Priority,
    Tag,
    Due,
}

impl Grouping {
    pub const ALL: [Self; 5] = [
        Self::Status,
        Self::Owner,
        Self::Priority,
        Self::Tag,
        Self::Due,
    ];

    pub fn first(scope: Scope) -> Self {
        match scope {
            Scope::Mine => Self::Due,
            Scope::Project(_) | Scope::Channel(_) => Self::Status,
        }
    }

    /// The board has no columns for days, because the calendar shows them
    /// better.
    #[must_use]
    pub fn on(self, layout: Layout) -> Self {
        match (self, layout) {
            (Self::Due, Layout::Board) => Self::Status,
            _ => self,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusFilter {
    /// Everything that is not finished.
    Open,
    /// Not finished, and nothing holds it up.
    Unblocked,
    /// Across projects.
    Kind(TaskStatus),
    /// One status of a project.
    Stage(StageId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DueFilter {
    Late,
    Today,
    /// From today until Sunday.
    ThisWeek,
    NoDate,
}

impl DueFilter {
    pub const ALL: [Self; 4] = [Self::Late, Self::Today, Self::ThisWeek, Self::NoDate];

    fn fits(self, task: &Task, now: Moment) -> bool {
        let Some(due) = task.due else {
            return self == Self::NoDate;
        };
        match self {
            Self::Late => task.is_late(now),
            Self::Today => due.day() == now.day(),
            Self::ThisWeek => (now.day()..=last_day_of_week(now)).contains(&due.day()),
            Self::NoDate => false,
        }
    }
}

/// The Sunday of the week.
pub(crate) fn last_day_of_week(now: Moment) -> u32 {
    now.day() + 6 - now.weekday()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldTest {
    Is(FieldValue),
    Filled,
    Empty,
}

/// What narrows a page down. Everything that is set has to fit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub query: String,
    pub owner: Option<MemberId>,
    pub tag: Option<TagId>,
    pub status: Option<StatusFilter>,
    pub priority: Option<Priority>,
    pub due: Option<DueFilter>,
    /// The Monday of the week it was finished in.
    pub finished: Option<u32>,
    /// At most one for each field.
    pub fields: Vec<(FieldId, FieldTest)>,
}

impl Filter {
    pub fn is_active(&self) -> bool {
        !self.query.trim().is_empty() || self.has_choices()
    }

    /// Whether something was chosen besides the words to search for.
    pub fn has_choices(&self) -> bool {
        self.owner.is_some()
            || self.tag.is_some()
            || self.status.is_some()
            || self.priority.is_some()
            || self.due.is_some()
            || self.finished.is_some()
            || !self.fields.is_empty()
    }

    pub fn field(&self, id: FieldId) -> Option<&FieldTest> {
        let mut fields = self.fields.iter();
        fields.find(|(field, _)| *field == id).map(|(_, test)| test)
    }

    pub fn set_field(&mut self, id: FieldId, test: Option<FieldTest>) {
        self.fields.retain(|(field, _)| *field != id);
        self.fields.extend(test.map(|test| (id, test)));
    }

    /// Whether a task fits everything that is set.
    pub fn fits(&self, task: &Task, data: &Workspace) -> bool {
        let query = self.query.trim().to_lowercase();
        self.owner.is_none_or(|id| task.is_worked_on_by(id))
            && self.priority.is_none_or(|it| task.priority == it)
            && self.due.is_none_or(|it| it.fits(task, data.now()))
            && self.finished.is_none_or(|monday| {
                let day = data.finished_day(task);
                day.is_some_and(|day| is_in_week(day, monday))
            })
            && self.status.is_none_or(|it| match it {
                StatusFilter::Open => task.status != TaskStatus::Done,
                StatusFilter::Unblocked => {
                    !matches!(task.status, TaskStatus::Done | TaskStatus::Blocked)
                }
                StatusFilter::Kind(kind) => task.status == kind,
                StatusFilter::Stage(stage) => task.stage() == stage,
            })
            && self.tag.is_none_or(|tag| data.tags_on(task).contains(&tag))
            && self.fields.iter().all(|(field, test)| {
                let value = data.field_value(task, *field);
                match test {
                    FieldTest::Is(wanted) => value == Some(wanted),
                    FieldTest::Filled => value.is_some(),
                    FieldTest::Empty => value.is_none(),
                }
            })
            && (query.is_empty()
                || task.title.to_lowercase().contains(&query)
                || task.searchable_keys().to_lowercase().contains(&query))
    }

    /// Without what was deleted since. Nobody could see why a page is empty
    /// because of a tag that is gone.
    #[must_use]
    pub fn living(&self, data: &Workspace) -> Self {
        let mut filter = self.clone();
        filter.tag = filter.tag.and_then(|tag| data.living_tags(&[tag]).pop());
        filter.status = filter.status.filter(|status| match status {
            StatusFilter::Stage(stage) => data.is_stage_live(*stage),
            _ => true,
        });
        filter.fields.retain(|(id, test)| {
            let Some(field) = data.field(*id).filter(|_| data.is_field_live(*id)) else {
                return false;
            };
            match test {
                FieldTest::Is(FieldValue::Choice(option)) => {
                    field.options().any(|it| it.id == *option)
                }
                _ => true,
            }
        });
        filter
    }
}

/// How a page is laid out, narrowed down, sorted, and grouped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewSetup {
    pub layout: Layout,
    pub sort: Sort,
    pub grouping: Grouping,
    pub filter: Filter,
}

impl ViewSetup {
    /// How a page looks before anyone changes it.
    pub fn first(scope: Scope) -> Self {
        Self {
            layout: Layout::List,
            sort: Sort::first(scope),
            grouping: Grouping::first(scope),
            filter: Filter::default(),
        }
    }

    /// The part that a name can be given to. Words that someone searches for
    /// are only meant for now.
    #[must_use]
    pub fn kept(&self) -> Self {
        let mut kept = self.clone();
        kept.filter.query.clear();
        kept
    }

    /// Everything in one line, in the words of the saved views.
    pub fn to_line(&self) -> String {
        to_line(self)
    }

    pub fn from_line(line: &str) -> Option<Self> {
        from_line(line)
    }

    /// The same for a page that opens again, without what is gone by now.
    #[must_use]
    pub fn again(&self, scope: Scope, data: &Workspace) -> Self {
        let mut setup = self.clone();
        let is_active = |id: MemberId| data.members().iter().any(|it| it.id == id);
        setup.filter = setup.filter.living(data);
        let filter = &mut setup.filter;
        filter.owner = filter.owner.filter(|id| is_active(*id));
        filter.fields.retain(|(_, test)| match test {
            FieldTest::Is(FieldValue::Person(id)) => is_active(*id),
            _ => true,
        });
        if setup.layout == Layout::Overview && !matches!(scope, Scope::Project(_)) {
            setup.layout = Layout::List;
        }
        setup
    }

    /// Whether two pages look the same. Not every layout sorts and groups.
    pub fn is_like(&self, other: &Self) -> bool {
        let of_page = |setup: &Self| {
            let order = setup.layout.has_order();
            let order = order.then(|| (setup.sort, setup.grouping.on(setup.layout)));
            (setup.layout, order)
        };
        let fields = |filter: &Filter| {
            let mut fields = filter.fields.clone();
            fields.sort_by_key(|(id, _)| *id);
            fields
        };
        let (mine, theirs) = (self.kept().filter, other.kept().filter);
        of_page(self) == of_page(other)
            && fields(&mine) == fields(&theirs)
            && Filter {
                fields: Vec::new(),
                ..mine
            } == Filter {
                fields: Vec::new(),
                ..theirs
            }
    }
}

/// A page that someone gave a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedView {
    pub id: ViewId,
    pub scope: Scope,
    pub name: Arc<str>,
    pub setup: ViewSetup,
    pub(crate) is_gone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ViewTrait {
    Name(Arc<str>),
    Setup(Box<ViewSetup>),
    IsGone(bool),
}

impl Entry for SavedView {
    type Id = ViewId;
    type Trait = ViewTrait;

    fn id(&self) -> ViewId {
        self.id
    }

    fn aspect(of: &ViewTrait) -> u64 {
        match of {
            ViewTrait::Name(_) => 0,
            ViewTrait::Setup(_) => 1,
            ViewTrait::IsGone(_) => 2,
        }
    }

    fn swap(&mut self, to: ViewTrait) -> Option<ViewTrait> {
        Some(match to {
            ViewTrait::Name(to) => ViewTrait::Name(std::mem::replace(&mut self.name, to)),
            ViewTrait::Setup(to) => {
                ViewTrait::Setup(Box::new(std::mem::replace(&mut self.setup, *to)))
            }
            ViewTrait::IsGone(to) => ViewTrait::IsGone(std::mem::replace(&mut self.is_gone, to)),
        })
    }
}

impl Workspace {
    /// The views saved for a page, the oldest first.
    pub fn views(&self, scope: Scope) -> impl Iterator<Item = &SavedView> {
        let views = self.setup.views.items.iter();
        views.filter(move |view| view.scope == scope && !view.is_gone)
    }

    pub fn view(&self, id: ViewId) -> Option<&SavedView> {
        self.setup.views.get(id).filter(|view| !view.is_gone)
    }

    pub fn check_view_name(
        &self,
        scope: Scope,
        typed: &str,
        except: Option<ViewId>,
    ) -> Result<String, NameProblem> {
        let others = self.views(scope).filter(|view| Some(view.id) != except);
        check_free_name(typed, LONGEST_NAME, others.map(|view| &*view.name))
    }

    pub fn save_view(
        &mut self,
        scope: Scope,
        typed: &str,
        setup: &ViewSetup,
    ) -> Result<ViewId, NameProblem> {
        let name = self.check_view_name(scope, typed, None)?.into();
        let id = self.mint_id();
        let id = ViewId(id.unwrap_or_else(|| self.setup.views.next_id()));
        self.setup.views.items.push(SavedView {
            id,
            scope,
            name,
            setup: setup.kept(),
            is_gone: false,
        });
        Ok(id)
    }

    pub fn rename_view(
        &mut self,
        id: ViewId,
        typed: &str,
    ) -> Result<Option<SetupChange>, NameProblem> {
        let Some(scope) = self.view(id).map(|view| view.scope) else {
            return Ok(None);
        };
        let name = self.check_view_name(scope, typed, Some(id))?;
        Ok(self.change_view(id, ViewTrait::Name(name.into())))
    }

    /// Makes a view look like the page does now.
    pub fn update_view(&mut self, id: ViewId, setup: &ViewSetup) -> Option<SetupChange> {
        self.change_view(id, ViewTrait::Setup(Box::new(setup.kept())))
    }

    pub(crate) fn undo_view(&mut self, ticket: usize) -> bool {
        let Some(id) = self.setup.views.undo(ticket) else {
            return false;
        };
        let Some(view) = self.view(id) else {
            return true;
        };
        let others = self.views(view.scope).filter(|other| other.id != id);
        let others: Vec<_> = others.map(|other| other.name.to_string()).collect();
        if let Some(name) = numbered_name(&view.name, LONGEST_NAME, &others) {
            self.setup.views.change(id, ViewTrait::Name(name));
        }
        true
    }

    pub fn delete_view(&mut self, id: ViewId) -> Option<SetupChange> {
        self.change_view(id, ViewTrait::IsGone(true))
    }

    fn change_view(&mut self, id: ViewId, to: ViewTrait) -> Option<SetupChange> {
        self.setup.views.change(id, to).map(SetupChange::View)
    }
}

stored! {
    struct SavedView { id, scope, name, setup, is_gone }
    struct ViewSetup { layout, sort, grouping, filter }
    struct Filter {
        query, owner, tag, status, priority, due, finished, fields,
    } if (|it| it.finished.is_none_or(|day| day < MOST_DAYS))
}

stored! {
    enum Scope { Mine, Project(it), Channel(it) }
    enum Layout { List, Board, Calendar, Timeline, Overview }
    enum Sort { Manual, Due, Priority }
    enum Grouping { Status, Owner, Priority, Tag, Due }
    enum StatusFilter { Open, Unblocked, Kind(it), Stage(it) }
    enum DueFilter { Late, Today, ThisWeek, NoDate }
    enum FieldTest { Is(it), Filled, Empty }
    enum ViewTrait { Name(it), Setup(it), IsGone(it) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FieldKind, TaskId, mock, mock::TODAY};

    const PROJECT: ProjectId = ProjectId(1);
    const PAGE: Scope = Scope::Project(PROJECT);

    fn fits(data: &Workspace, filter: &Filter) -> Vec<u64> {
        let tasks = data.tasks().filter(|task| task.project == PROJECT);
        let tasks = tasks.filter(|task| filter.fits(task, data));
        tasks.map(|task| task.id.0).collect()
    }

    #[test]
    fn ranges_of_days_follow_the_calendar() {
        let data = mock::workspace();
        let due = |due| {
            fits(
                &data,
                &Filter {
                    due: Some(due),
                    ..Filter::default()
                },
            )
        };
        // Finished work is never late, although two of them were due before.
        assert_eq!(due(DueFilter::Late), [209, 207]);
        assert_eq!(due(DueFilter::Today), [214, 216, 199]);
        // Today is Friday, so the week has two more days.
        assert_eq!(due(DueFilter::ThisWeek), [214, 216, 201, 199]);
        assert_eq!(due(DueFilter::NoDate), [211, 220]);
        assert_eq!(last_day_of_week(Moment::new(TODAY, 0, 0)), TODAY + 2);
    }

    #[test]
    fn everything_that_is_set_has_to_fit() {
        let data = mock::workspace();
        let mut filter = Filter {
            status: Some(StatusFilter::Open),
            priority: Some(Priority::High),
            ..Filter::default()
        };
        assert_eq!(fits(&data, &filter), [214, 216, 207, 212, 199]);
        filter.due = Some(DueFilter::Today);
        filter.owner = Some(MemberId(3));
        assert_eq!(fits(&data, &filter), [214, 199]);
        let review = data.stage_for(PROJECT, TaskStatus::InReview);
        filter.status = Some(StatusFilter::Stage(review));
        assert_eq!(fits(&data, &filter), [199]);
        filter.status = Some(StatusFilter::Kind(TaskStatus::Blocked));
        assert_eq!(fits(&data, &filter), [] as [u64; 0]);
    }

    #[test]
    fn a_field_narrows_a_page_until_it_is_deleted() {
        let mut data = mock::workspace();
        let field = data.add_field(PROJECT, "Disetujui", FieldKind::Checkbox);
        let field = field.expect("free");
        data.set_task_field(TaskId(214), field, Some(FieldValue::Checked));
        let mut filter = Filter::default();
        filter.set_field(field, Some(FieldTest::Is(FieldValue::Checked)));
        assert_eq!(fits(&data, &filter), [214]);
        filter.set_field(field, Some(FieldTest::Empty));
        assert_eq!(filter.fields.len(), 1);
        assert!(!fits(&data, &filter).contains(&214));

        let deleted = data.delete_field(field).expect("it is there");
        assert!(!filter.living(&data).is_active());
        data.undo_setup(deleted);
        assert_eq!(filter.living(&data), filter);
    }

    #[test]
    fn a_page_opens_again_without_what_is_gone() {
        let mut data = mock::workspace();
        let field = data.add_field(PROJECT, "Penanggung", FieldKind::Person);
        let field = field.expect("free");
        let mut setup = ViewSetup::first(PAGE);
        setup.layout = Layout::Overview;
        setup.sort = Sort::Priority;
        setup.filter.query = "rak \n é".into();
        setup.filter.priority = Some(Priority::High);
        setup.filter.owner = Some(MemberId(3));
        setup.filter.tag = data.tags.first().map(|tag| tag.id);
        let review = data.stage_for(PROJECT, TaskStatus::InReview);
        setup.filter.status = Some(StatusFilter::Stage(review));
        let person = FieldTest::Is(FieldValue::Person(MemberId(3)));
        setup.filter.set_field(field, Some(person));
        let line = setup.to_line();
        assert!(line.chars().all(|it| it.is_ascii_alphanumeric()));
        let read = ViewSetup::from_line(&line).expect("the same");
        assert_eq!(read, setup);
        assert_eq!(read.again(PAGE, &data), setup);

        let nobody = MemberId(9_999);
        let mut gone = read.clone();
        gone.filter.owner = Some(nobody);
        gone.filter.tag = Some(TagId(9_999));
        gone.filter.status = Some(StatusFilter::Stage(StageId(9_999)));
        let person = FieldTest::Is(FieldValue::Person(nobody));
        gone.filter.set_field(field, Some(person));
        let rest = Filter {
            query: "rak \n é".into(),
            priority: Some(Priority::High),
            ..Filter::default()
        };
        assert_eq!(gone.again(PAGE, &data).filter, rest);
        assert_eq!(gone.again(Scope::Mine, &data).layout, Layout::List);

        for damaged in ["", "0", "zz", "é", &line[2..], &line[..line.len() - 2]] {
            assert_eq!(ViewSetup::from_line(damaged), None);
        }
    }

    #[test]
    fn a_view_keeps_everything_but_the_search() {
        let mut data = mock::workspace();
        let mut setup = ViewSetup::first(PAGE);
        setup.layout = Layout::Board;
        setup.filter.query = "rak".into();
        setup.filter.priority = Some(Priority::Urgent);
        let count = data.views(PAGE).count();
        let id = data
            .save_view(PAGE, " Yang  mendesak ", &setup)
            .expect("free");
        assert_eq!(data.views(PAGE).count(), count + 1);
        let view = data.view(id).expect("it exists");
        assert_eq!(
            (&*view.name, &*view.setup.filter.query),
            ("Yang mendesak", "")
        );
        assert!(view.setup.is_like(&setup));
        assert_eq!(
            data.save_view(PAGE, "yang mendesak", &setup),
            Err(NameProblem::Taken)
        );
        // Another page has its own names.
        assert!(data.save_view(Scope::Mine, "Yang mendesak", &setup).is_ok());
    }

    #[test]
    fn views_are_changed_and_deleted_with_a_way_back() {
        let mut data = mock::workspace();
        let first = ViewSetup::first(PAGE);
        let id = data.save_view(PAGE, "Saya", &first).expect("free");
        let mut other = first.clone();
        other.sort = Sort::Due;
        assert_eq!(data.update_view(id, &first), None);
        let updated = data.update_view(id, &other).expect("a change");
        let renamed = data
            .rename_view(id, "Kami")
            .expect("free")
            .expect("a change");
        let deleted = data.delete_view(id).expect("it exists");
        assert!(data.view(id).is_none());
        for change in [updated, deleted, renamed] {
            assert!(data.undo_setup(change));
        }
        let view = data.view(id).expect("it is back");
        assert_eq!((&*view.name, &view.setup), ("Saya", &first));
    }

    #[test]
    fn pages_are_alike_when_nobody_sees_a_difference() {
        let mut one = ViewSetup::first(Scope::Mine);
        one.layout = Layout::Board;
        let mut other = one.clone();
        other.grouping = Grouping::Status;
        assert!(one.is_like(&other));
        other.sort = Sort::Priority;
        assert!(!one.is_like(&other));
        (one.layout, other.layout) = (Layout::Calendar, Layout::Calendar);
        assert!(one.is_like(&other));
        other.filter.due = Some(DueFilter::Late);
        assert!(!one.is_like(&other));
    }
}
