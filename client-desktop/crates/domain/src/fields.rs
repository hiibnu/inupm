//! What a project wants to know about its tasks besides what every task has.

use crate::clock::MOST_DAYS;
use crate::codec::{Read, Reader, Stored, Writer, stored};
use std::sync::Arc;

use crate::{
    ChangeKind, FieldId, MemberId, NameProblem, OptionId, ProjectId, SetupChange, Task, TaskId,
    Workspace,
    setup::{Entry, check_free_name, numbered_name},
};

/// In characters. It has to fit next to its value in the panel of a task.
const LONGEST_NAME: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Choice,
    Date,
    Person,
    Checkbox,
}

impl FieldKind {
    pub const ALL: [Self; 6] = [
        Self::Text,
        Self::Number,
        Self::Choice,
        Self::Date,
        Self::Person,
        Self::Checkbox,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub id: FieldId,
    pub project: ProjectId,
    pub name: Arc<str>,
    pub kind: FieldKind,
    /// Whether the list and the cards show it.
    pub is_shown: bool,
    /// Also those that were deleted. Ask [`Field::options`].
    options: Vec<FieldOption>,
    is_gone: bool,
}

/// One of the values that people can choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldOption {
    pub id: OptionId,
    pub name: Arc<str>,
    /// Which of the pastels it has.
    pub color: u64,
    is_gone: bool,
}

/// A number with up to three decimals, in thousandths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Amount(i64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldValue {
    Text(Arc<str>),
    Number(Amount),
    Choice(OptionId),
    /// A day, as in [`Moment::day`](crate::Moment::day).
    Date(u32),
    Person(MemberId),
    /// A checkbox without a tick has no value.
    Checked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FieldTrait {
    Name(Arc<str>),
    IsGone(bool),
    IsShown(bool),
    OptionName(OptionId, Arc<str>),
    IsOptionGone(OptionId, bool),
}

impl FieldValue {
    fn kind(&self) -> FieldKind {
        match self {
            Self::Text(_) => FieldKind::Text,
            Self::Number(_) => FieldKind::Number,
            Self::Choice(_) => FieldKind::Choice,
            Self::Date(_) => FieldKind::Date,
            Self::Person(_) => FieldKind::Person,
            Self::Checked => FieldKind::Checkbox,
        }
    }
}

impl Amount {
    const UNIT: i64 = 1000;

    pub const fn whole(number: i64) -> Self {
        Self(number * Self::UNIT)
    }

    pub(crate) const fn thousandths(number: i64) -> Self {
        Self(number)
    }

    pub(crate) const fn in_thousandths(self) -> i64 {
        self.0
    }

    /// The whole number, if it is one.
    pub const fn as_whole(self) -> Option<i64> {
        if self.0 % Self::UNIT == 0 {
            Some(self.0 / Self::UNIT)
        } else {
            None
        }
    }

    /// Reads what someone typed. The other mark of the language only groups the
    /// digits: 1.250,5 with a decimal comma is one thousand and some.
    pub fn parse(typed: &str, decimal: char) -> Option<Self> {
        let typed = typed.trim();
        let (is_negative, digits) = match typed.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, typed),
        };
        let (whole, part) = digits.split_once(decimal).unwrap_or((digits, ""));
        let grouping = if decimal == ',' { '.' } else { ',' };
        let mut groups = whole.split(grouping).rev();
        // Someone who writes 1.5 with a decimal comma does not mean fifteen.
        if whole.contains(grouping)
            && !(groups
                .next_back()
                .is_some_and(|first| (1..=3).contains(&first.trim().len()))
                && groups.all(|group| group.trim().len() == 3))
        {
            return None;
        }
        let whole = whole.replace([grouping, ' '], "");
        let is_number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        if whole.is_empty() || part.len() > 3 || !is_number(&whole) || !is_number(part) {
            return None;
        }
        let whole: i64 = whole.parse().ok()?;
        let part: i64 = format!("{part:0<3}").parse().ok()?;
        let amount = whole.checked_mul(Self::UNIT)?.checked_add(part)?;
        Some(Self(if is_negative { -amount } else { amount }))
    }

    /// How far it is on the way between two others, in percent.
    pub fn progress(self, from: Self, to: Self) -> u32 {
        let (way, gone) = (
            i128::from(to.0) - i128::from(from.0),
            i128::from(self.0) - i128::from(from.0),
        );
        let percent = (gone * 100).checked_div(way).unwrap_or(0);
        u32::try_from(percent.clamp(0, 100)).unwrap_or(0)
    }

    /// Writes it the way a language does.
    pub fn label(self, decimal: char) -> String {
        let grouping = if decimal == ',' { '.' } else { ',' };
        let (whole, part) = (
            (self.0 / Self::UNIT).unsigned_abs().to_string(),
            (self.0 % Self::UNIT).unsigned_abs(),
        );
        let mut label = String::new();
        if self.0 < 0 {
            label.push('-');
        }
        for (ix, digit) in whole.chars().enumerate() {
            if ix > 0 && (whole.len() - ix).is_multiple_of(3) {
                label.push(grouping);
            }
            label.push(digit);
        }
        if part > 0 {
            label.push(decimal);
            label.push_str(format!("{part:03}").trim_end_matches('0'));
        }
        label
    }
}

impl Entry for Field {
    type Id = FieldId;
    type Trait = FieldTrait;

    fn id(&self) -> FieldId {
        self.id
    }

    fn aspect(of: &FieldTrait) -> u64 {
        match of {
            FieldTrait::Name(_) => 0,
            FieldTrait::IsGone(_) => 1,
            FieldTrait::IsShown(_) => 2,
            FieldTrait::OptionName(id, _) => 4 + id.0 * 2,
            FieldTrait::IsOptionGone(id, _) => 5 + id.0 * 2,
        }
    }

    fn swap(&mut self, to: FieldTrait) -> Option<FieldTrait> {
        Some(match to {
            FieldTrait::Name(to) => FieldTrait::Name(std::mem::replace(&mut self.name, to)),
            FieldTrait::IsGone(to) => FieldTrait::IsGone(std::mem::replace(&mut self.is_gone, to)),
            FieldTrait::IsShown(to) => {
                FieldTrait::IsShown(std::mem::replace(&mut self.is_shown, to))
            }
            FieldTrait::OptionName(id, to) => {
                FieldTrait::OptionName(id, std::mem::replace(&mut self.option_mut(id)?.name, to))
            }
            FieldTrait::IsOptionGone(id, to) => FieldTrait::IsOptionGone(
                id,
                std::mem::replace(&mut self.option_mut(id)?.is_gone, to),
            ),
        })
    }
}

impl FieldOption {
    /// One that a server knows.
    pub(crate) fn shared(id: OptionId, name: Arc<str>, color: u64) -> Self {
        Self {
            id,
            name,
            color,
            is_gone: false,
        }
    }
}

impl Field {
    /// One that a server knows.
    pub(crate) fn shared(
        id: FieldId,
        project: ProjectId,
        name: Arc<str>,
        kind: FieldKind,
        is_shown: bool,
        options: Vec<FieldOption>,
    ) -> Self {
        Self {
            id,
            project,
            name,
            kind,
            is_shown,
            options,
            is_gone: false,
        }
    }

    /// Takes over new options, colours, and the order of a server. Returns what
    /// else changed, for [`Register::follow`](crate::setup::Register::follow).
    fn follow_options(&mut self, wanted: &[FieldOption]) -> Vec<FieldTrait> {
        let mut changes = Vec::new();
        for option in &self.options {
            let known = wanted.iter().find(|it| it.id == option.id);
            changes.push(FieldTrait::IsOptionGone(option.id, known.is_none()));
            if let Some(known) = known {
                changes.push(FieldTrait::OptionName(option.id, known.name.clone()));
            }
        }
        for option in wanted {
            match self.option_mut(option.id) {
                Some(known) => known.color = option.color,
                None => self.options.push(option.clone()),
            }
        }
        let place = |id| wanted.iter().position(|it| it.id == id);
        self.options
            .sort_by_key(|it| place(it.id).unwrap_or(usize::MAX));
        changes
    }

    /// What people can choose from.
    pub fn options(&self) -> impl Iterator<Item = &FieldOption> {
        self.options.iter().filter(|option| !option.is_gone)
    }

    /// Also finds one that was deleted, because a history may mention it.
    pub fn option(&self, id: OptionId) -> Option<&FieldOption> {
        self.options.iter().find(|option| option.id == id)
    }

    fn option_mut(&mut self, id: OptionId) -> Option<&mut FieldOption> {
        self.options.iter_mut().find(|option| option.id == id)
    }

    /// Whether a value still means something.
    fn knows(&self, value: &FieldValue) -> bool {
        match value {
            FieldValue::Choice(id) => self.options().any(|option| option.id == *id),
            value => value.kind() == self.kind,
        }
    }
}

impl Workspace {
    /// The fields of a project, in the order they were added.
    pub fn fields(&self, project: ProjectId) -> impl Iterator<Item = &Field> + Clone {
        let fields = self.setup.fields.items.iter();
        fields.filter(move |field| field.project == project && !field.is_gone)
    }

    /// Also finds a field that was deleted, because a history may mention it.
    pub fn field(&self, id: FieldId) -> Option<&Field> {
        self.setup.fields.get(id)
    }

    pub fn is_field_live(&self, id: FieldId) -> bool {
        self.field(id).is_some_and(|field| !field.is_gone)
    }

    /// What a task says in a field of its project.
    pub fn field_value<'a>(&self, task: &'a Task, id: FieldId) -> Option<&'a FieldValue> {
        let field = self.field(id)?;
        let (_, value) = task.fields.iter().find(|(field, _)| *field == id)?;
        let is_there = field.project == task.project && !field.is_gone && field.knows(value);
        is_there.then_some(value)
    }

    /// What the list and the cards show about a task, in the order of the
    /// fields.
    pub fn shown_fields<'a>(&'a self, task: &'a Task) -> Vec<(&'a Field, &'a FieldValue)> {
        // Most tasks have none, and long lists ask for each of them.
        if task.fields.is_empty() {
            return Vec::new();
        }
        self.fields(task.project)
            .filter(|field| field.is_shown)
            .filter_map(|field| Some((field, self.field_value(task, field.id)?)))
            .collect()
    }

    /// Fills in a field of a task, or empties it.
    pub fn set_task_field(&mut self, id: TaskId, field: FieldId, to: Option<FieldValue>) -> bool {
        let to = to.and_then(|value| match value {
            FieldValue::Text(text) => {
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                (!text.is_empty()).then(|| FieldValue::Text(text.into()))
            }
            value => Some(value),
        });
        let (Some(task), Some(known)) = (self.task(id), self.field(field)) else {
            return false;
        };
        let is_possible = known.project == task.project
            && !known.is_gone
            && to.as_ref().is_none_or(|value| known.knows(value))
            && match to {
                Some(FieldValue::Person(person)) => self.can_work_on(id, person),
                _ => true,
            };
        let from = self.field_value(task, field).cloned();
        if !is_possible || from == to {
            return false;
        }
        self.change_task(id, |task| {
            task.fields.retain(|(other, _)| *other != field);
            task.fields.extend(to.clone().map(|value| (field, value)));
            Some(ChangeKind::Field {
                id: field,
                from,
                to,
            })
        })
    }

    pub fn check_field_name(
        &self,
        project: ProjectId,
        typed: &str,
        except: Option<FieldId>,
    ) -> Result<String, NameProblem> {
        self.check_set_up_in(project)?;
        let others = self.fields(project).filter(|it| Some(it.id) != except);
        check_free_name(typed, LONGEST_NAME, others.map(|field| &*field.name))
    }

    pub fn add_field(
        &mut self,
        project: ProjectId,
        typed: &str,
        kind: FieldKind,
    ) -> Result<FieldId, NameProblem> {
        let name = self.check_field_name(project, typed, None)?.into();
        let id = self.mint_id();
        let id = FieldId(id.unwrap_or_else(|| self.setup.fields.next_id()));
        self.setup.fields.items.push(Field {
            id,
            project,
            name,
            kind,
            is_shown: false,
            options: Vec::new(),
            is_gone: false,
        });
        Ok(id)
    }

    pub fn rename_field(
        &mut self,
        id: FieldId,
        typed: &str,
    ) -> Result<Option<SetupChange>, NameProblem> {
        let Some(project) = self.field(id).map(|field| field.project) else {
            return Ok(None);
        };
        let name = self.check_field_name(project, typed, Some(id))?;
        Ok(self.change_field(id, FieldTrait::Name(name.into())))
    }

    fn change_field(&mut self, id: FieldId, to: FieldTrait) -> Option<SetupChange> {
        self.check_set_up_in(self.field(id)?.project).ok()?;
        self.setup.fields.change(id, to).map(SetupChange::Field)
    }

    /// Says whether the list and the cards show a field.
    pub fn show_field(&mut self, id: FieldId, is_shown: bool) -> bool {
        let to = FieldTrait::IsShown(is_shown);
        self.change_field(id, to).is_some()
    }

    pub(crate) fn undo_field(&mut self, ticket: usize) -> bool {
        let Some((id, aspect)) = self.setup.fields.undo_aspect(ticket) else {
            return false;
        };
        let Some(field) = self.field(id) else {
            return true;
        };
        if !field.is_gone {
            let others = self.fields(field.project).filter(|other| other.id != id);
            let others: Vec<_> = others.map(|other| other.name.to_string()).collect();
            if let Some(name) = numbered_name(&field.name, LONGEST_NAME, &others) {
                self.setup.fields.change(id, FieldTrait::Name(name));
            }
        }
        self.part_option(id, aspect);
        true
    }

    /// Gives an option that returned a name of its own.
    fn part_option(&mut self, field: FieldId, aspect: u64) -> Option<()> {
        let of = |it: &&FieldOption| {
            let option = FieldTrait::IsOptionGone(it.id, false);
            aspect == Field::aspect(&option) || aspect + 1 == Field::aspect(&option)
        };
        let known = self.field(field)?;
        let option = known.options().find(of)?;
        let others = known.options().filter(|other| other.id != option.id);
        let others: Vec<_> = others.map(|other| other.name.to_string()).collect();
        let name = numbered_name(&option.name, LONGEST_NAME, &others)?;
        let to = FieldTrait::OptionName(option.id, name);
        self.setup.fields.change(field, to).map(|_| ())
    }

    /// Takes over the fields that a server says a project has. A deleted one
    /// stays, and so does what tasks say in it.
    pub(crate) fn follow_fields(&mut self, project: ProjectId, wanted: &[Field]) -> bool {
        let shown = self.fields(project);
        let is_same = |(shown, wanted): (&Field, &Field)| {
            (shown.id, &shown.name, shown.is_shown) == (wanted.id, &wanted.name, wanted.is_shown)
                && shown.options().eq(&wanted.options)
        };
        if shown.clone().count() == wanted.len() && shown.clone().zip(wanted).all(is_same) {
            return false;
        }
        let gone = shown.filter(|it| wanted.iter().all(|other| other.id != it.id));
        let gone: Vec<_> = gone.map(|it| it.id).collect();
        let fields = &mut self.setup.fields;
        for field in wanted {
            let Some(known) = fields.items.iter_mut().find(|it| it.id == field.id) else {
                fields.items.push(field.clone());
                continue;
            };
            for change in known.follow_options(&field.options) {
                fields.follow(field.id, change);
            }
            fields.follow(field.id, FieldTrait::Name(field.name.clone()));
            fields.follow(field.id, FieldTrait::IsShown(field.is_shown));
            fields.follow(field.id, FieldTrait::IsGone(false));
        }
        for id in gone {
            fields.follow(id, FieldTrait::IsGone(true));
        }
        let place = |id| wanted.iter().position(|it| it.id == id);
        let items = &mut fields.items;
        items.sort_by_key(|it| (it.project != project, place(it.id).unwrap_or(usize::MAX)));
        true
    }

    /// Tasks keep what they say in it, so everything returns with the field.
    pub fn delete_field(&mut self, id: FieldId) -> Option<SetupChange> {
        self.change_field(id, FieldTrait::IsGone(true))
    }

    pub fn check_option_name(
        &self,
        field: FieldId,
        typed: &str,
        except: Option<OptionId>,
    ) -> Result<String, NameProblem> {
        let known = self.field(field).ok_or(NameProblem::NotAllowed)?;
        self.check_set_up_in(known.project)?;
        let options = known.options();
        let others = options.filter(|option| Some(option.id) != except);
        check_free_name(typed, LONGEST_NAME, others.map(|option| &*option.name))
    }

    /// Adds something to choose to a field that is a choice.
    pub fn add_option(
        &mut self,
        field: FieldId,
        typed: &str,
    ) -> Result<Option<OptionId>, NameProblem> {
        let name = self.check_option_name(field, typed, None)?.into();
        let minted = self.mint_id();
        let mut fields = self.setup.fields.items.iter_mut();
        let Some(field) = fields.find(|it| it.id == field && it.kind == FieldKind::Choice) else {
            return Ok(None);
        };
        // Options are never removed, so the count is free. As a colour it is
        // another one than those beside it.
        let next = field.options.len() as u64 + 1;
        let id = OptionId(minted.unwrap_or(next));
        field.options.push(FieldOption {
            id,
            name,
            color: next,
            is_gone: false,
        });
        Ok(Some(id))
    }

    pub fn rename_option(
        &mut self,
        field: FieldId,
        id: OptionId,
        typed: &str,
    ) -> Result<Option<SetupChange>, NameProblem> {
        let name = self.check_option_name(field, typed, Some(id))?;
        Ok(self.change_field(field, FieldTrait::OptionName(id, name.into())))
    }

    pub fn delete_option(&mut self, field: FieldId, id: OptionId) -> Option<SetupChange> {
        self.change_field(field, FieldTrait::IsOptionGone(id, true))
    }
}

stored! {
    struct Field { id, project, name, kind, is_shown, options, is_gone }
    struct FieldOption { id, name, color, is_gone }
}

stored! {
    enum FieldValue {
        Text(it), Number(it), Choice(it), Date(it), Person(it), Checked,
    } if (|it| !matches!(it, FieldValue::Date(day) if *day >= MOST_DAYS))
    enum FieldKind { Text, Number, Choice, Date, Person, Checkbox }
    enum FieldTrait {
        Name(it), IsGone(it), IsShown(it), OptionName(one, two), IsOptionGone(one, two),
    }
}

impl Stored for Amount {
    fn write(&self, out: &mut Writer) {
        self.0.write(out);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        i64::read(from).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    const PROJECT: ProjectId = ProjectId(1);
    const PRIVATE: ProjectId = ProjectId(4);
    const TASK: TaskId = TaskId(214);

    fn add(workspace: &mut Workspace, name: &str, kind: FieldKind) -> FieldId {
        workspace
            .add_field(PROJECT, name, kind)
            .expect("a free name")
    }

    fn value(workspace: &Workspace, id: FieldId) -> Option<FieldValue> {
        let task = workspace.task(TASK).expect("it exists");
        workspace.field_value(task, id).cloned()
    }

    #[test]
    fn a_number_is_read_and_written_in_each_language() {
        let read = |typed| Amount::parse(typed, ',');
        assert_eq!(read(" 1.250,5 "), Some(Amount(1_250_500)));
        assert_eq!(Amount::parse("1,250.5", '.'), Some(Amount(1_250_500)));
        assert_eq!(read("2.500.000"), Some(Amount::whole(2_500_000)));
        assert_eq!(read("-12"), Some(Amount::whole(-12)));
        for typed in [
            "",
            "-",
            "dua",
            "1,2345",
            "1.5",
            "1250.500",
            ".500",
            "1,2,3",
            ",5",
            "99999999999999999999",
        ] {
            assert_eq!(read(typed), None, "{typed}");
        }
        assert_eq!(Amount(1_250_500).label(','), "1.250,5");
        assert_eq!(Amount(-500).label('.'), "-0.5");
        assert_eq!(Amount::whole(1_000_000).label(','), "1.000.000");
        assert_eq!(Amount::whole(999).label(','), "999");
    }

    #[test]
    fn a_field_takes_only_what_fits_it() {
        let mut workspace = mock::workspace();
        let id = add(&mut workspace, "Biaya", FieldKind::Number);
        let text = FieldValue::Text("Mahal".into());
        assert!(!workspace.set_task_field(TASK, id, Some(text)));
        let cost = FieldValue::Number(Amount::whole(12));
        assert!(workspace.set_task_field(TASK, id, Some(cost.clone())));
        assert!(!workspace.set_task_field(TASK, id, Some(cost.clone())));
        assert_eq!(value(&workspace, id), Some(cost.clone()));
        // A task of another project has no such field.
        assert!(!workspace.set_task_field(TaskId(1046), id, Some(cost)));

        let note = add(&mut workspace, "Catatan", FieldKind::Text);
        let typed = FieldValue::Text("  dua \n kata ".into());
        assert!(workspace.set_task_field(TASK, note, Some(typed)));
        assert_eq!(
            value(&workspace, note),
            Some(FieldValue::Text("dua kata".into()))
        );
        assert!(workspace.set_task_field(TASK, note, Some(FieldValue::Text(" ".into()))));
        assert_eq!(value(&workspace, note), None);
    }

    #[test]
    fn second_thoughts_about_a_field_leave_no_trace() {
        let mut workspace = mock::workspace();
        let id = add(&mut workspace, "Disetujui", FieldKind::Checkbox);
        let before = workspace.task(TASK).expect("there").history.clone();
        workspace.set_task_field(TASK, id, Some(FieldValue::Checked));
        assert_eq!(
            workspace.task(TASK).expect("there").history.len(),
            before.len() + 1
        );
        workspace.set_task_field(TASK, id, None);
        assert_eq!(workspace.task(TASK).expect("there").history, before);
    }

    #[test]
    fn values_return_with_their_field_and_their_option() {
        let mut workspace = mock::workspace();
        let id = add(&mut workspace, "Cabang", FieldKind::Choice);
        assert_eq!(workspace.add_option(id, " "), Err(NameProblem::Missing));
        let option = workspace
            .add_option(id, "Cikarang")
            .expect("free")
            .expect("a choice");
        assert_eq!(
            workspace.add_option(id, "cikarang"),
            Err(NameProblem::Taken)
        );
        let chosen = Some(FieldValue::Choice(option));
        assert!(workspace.set_task_field(TASK, id, chosen.clone()));

        let no_option = workspace.delete_option(id, option).expect("it is there");
        assert_eq!(value(&workspace, id), None);
        let no_field = workspace.delete_field(id).expect("it is there");
        assert_eq!(workspace.delete_field(id), None);
        assert!(workspace.undo_setup(no_option));
        assert_eq!(value(&workspace, id), None);
        assert!(workspace.undo_setup(no_field));
        assert!(!workspace.undo_setup(no_field));
        assert_eq!(value(&workspace, id), chosen);
        // Its name was free in the meantime.
        assert_eq!(
            workspace.check_field_name(PROJECT, "cabang", None),
            Err(NameProblem::Taken)
        );
    }

    #[test]
    fn a_task_finds_its_fields_again_when_it_comes_back() {
        let mut workspace = mock::workspace();
        let id = add(&mut workspace, "Biaya", FieldKind::Number);
        workspace.show_field(id, true);
        let cost = Some(FieldValue::Number(Amount::whole(12)));
        workspace.set_task_field(TASK, id, cost.clone());
        let shown = |workspace: &Workspace| {
            let task = workspace.task(TASK).expect("there");
            let mut fields = workspace.shown_fields(task).into_iter();
            fields.any(|(field, _)| field.id == id)
        };
        assert!(shown(&workspace));
        let moved = workspace
            .move_to_project(TASK, ProjectId(2))
            .expect("another");
        assert_eq!(value(&workspace, id), None);
        assert!(!shown(&workspace));
        workspace.undo_place(&moved);
        assert_eq!(value(&workspace, id), cost);
        workspace.show_field(id, false);
        assert!(!shown(&workspace));
    }

    #[test]
    fn a_private_task_names_nobody_else() {
        let mut workspace = mock::workspace();
        let id = workspace
            .add_field(PRIVATE, "Teman", FieldKind::Person)
            .expect("free");
        let task = TaskId(3003);
        assert!(!workspace.set_task_field(task, id, Some(FieldValue::Person(MemberId(2)))));
        assert!(workspace.set_task_field(task, id, Some(FieldValue::Person(MemberId(1)))));
    }
}
