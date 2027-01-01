//! Words that people put on tasks to find what belongs together, across
//! projects.

use crate::codec::stored;
use std::{collections::HashMap, sync::Arc};

use crate::{ChangeKind, NameProblem, TagId, Task, TaskId, Workspace, ledger::Ledger};

/// In characters. A tag has to fit next to the title of a task.
const LONGEST_TAG: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub id: TagId,
    pub name: Arc<str>,
    /// Which of the pastels it has.
    pub color: u64,
    pub(crate) fate: Fate,
    /// Only this computer has it so far. A server hears of it once it stands on
    /// something.
    pub(crate) is_unsent: bool,
    /// On a server only the current member has it, for their private project.
    pub(crate) is_private: bool,
}

/// What became of a tag. Tasks keep the tag that was put on them, and this
/// says what it means now, so that it can be taken back at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fate {
    Live,
    Deleted,
    MergedInto(TagId),
}

impl Tag {
    pub(crate) fn new(id: TagId, name: Arc<str>) -> Self {
        Self {
            id,
            name,
            color: id.0,
            fate: Fate::Live,
            is_unsent: false,
            is_private: false,
        }
    }
}

/// Everything that can be taken back about tags.
#[derive(Clone, Debug, Default)]
pub(crate) struct TagLog {
    names: Ledger<TagId, Arc<str>>,
    colors: Ledger<TagId, u64>,
    fates: Ledger<TagId, Fate>,
    /// Forgotten tags that lost their name to another one: the ticket of the
    /// new name, and the one of their fate.
    outnamed: Vec<(usize, usize)>,
}

/// A change of a tag itself. [`Workspace::undo_tag_change`] takes it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagChange {
    Name(usize),
    Color(usize),
    Fate(usize),
}

/// The name that a tag would get.
pub fn check_tag_name(name: &str) -> Result<String, NameProblem> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(NameProblem::Missing);
    }
    if name.chars().count() > LONGEST_TAG {
        return Err(NameProblem::TooLong);
    }
    Ok(name)
}

impl Workspace {
    /// Also finds a tag that was deleted, because a history may mention it.
    pub fn tag(&self, id: TagId) -> Option<&Tag> {
        self.tags.iter().find(|tag| tag.id == id)
    }

    /// The tags of a task, in the order they were added.
    pub fn tags_on(&self, task: &Task) -> Vec<TagId> {
        self.living_tags(&task.tags)
    }

    /// What some tags mean now that others were deleted or merged.
    pub fn living_tags(&self, ids: &[TagId]) -> Vec<TagId> {
        let mut tags = Vec::with_capacity(ids.len());
        for tag in ids.iter().filter_map(|id| self.living(*id)) {
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        tags
    }

    /// What a tag that was put on a task means now.
    pub(crate) fn living(&self, id: TagId) -> Option<TagId> {
        let mut id = id;
        // Tags only merge into living ones. A file could say otherwise, and a
        // circle ends after every tag was visited once.
        for _ in 0..self.tags.len() {
            match self.tag(id)?.fate {
                Fate::Live => return Some(id),
                Fate::Deleted => return None,
                Fate::MergedInto(other) => id = other,
            }
        }
        None
    }

    /// The tags in use, by name. One that no task has any more is forgotten.
    pub fn used_tags(&self) -> Vec<&Tag> {
        self.tag_uses().into_iter().map(|(tag, _)| tag).collect()
    }

    /// Those of them that a rule can name. A server refuses private ones.
    pub fn tags_for_rules(&self) -> Vec<&Tag> {
        let mut tags = self.used_tags();
        tags.retain(|tag| !tag.is_private);
        tags
    }

    /// The tags in use, by name, each with the number of its tasks.
    pub fn tag_uses(&self) -> Vec<(&Tag, usize)> {
        let mut uses: HashMap<TagId, usize> = HashMap::new();
        for tag in self.tasks().flat_map(|task| self.tags_on(task)) {
            *uses.entry(tag).or_default() += 1;
        }
        let mut tags: Vec<_> = self
            .tags
            .iter()
            .filter_map(|tag| Some((tag, *uses.get(&tag.id)?)))
            .collect();
        tags.sort_by_key(|(tag, _)| tag.name.to_lowercase());
        tags
    }

    fn is_tag_used(&self, id: TagId) -> bool {
        let mut tasks = self.tasks.values();
        tasks.any(|task| self.tags_on(task).contains(&id))
    }

    fn living_tag_named(&self, name: &str) -> Option<TagId> {
        let key = name.to_lowercase();
        let mut living = self.tags.iter().filter(|tag| tag.fate == Fate::Live);
        living
            .find(|tag| tag.name.to_lowercase() == key)
            .map(|tag| tag.id)
    }

    /// The tag with a name, whatever its capitals. It is made when there is
    /// none yet.
    pub fn tag_named(&mut self, name: &str) -> Result<TagId, NameProblem> {
        let name = check_tag_name(name)?;
        if let Some(id) = self.living_tag_named(&name) {
            // A forgotten one comes back the way it is written now.
            // On a server, someone may use it where this person cannot look.
            if !self.is_on_server() && !self.is_tag_used(id) {
                self.change_tag(id, |tag| tag.name = name.into());
            }
            return Ok(id);
        }
        if self.is_on_server() {
            self.check_set_up()?;
        }
        // Tags are never removed, so the count is free.
        let next = self.tags.len() as u64 + 1;
        let id = TagId(self.mint_id().unwrap_or(next));
        self.tags.push(Tag {
            is_unsent: self.is_on_server(),
            ..Tag::new(id, name.into())
        });
        Ok(id)
    }

    /// Puts a tag on a task or takes it off.
    pub fn set_tagged(&mut self, task: TaskId, tag: TagId, is_tagged: bool) -> bool {
        let Some(tag) = self.living(tag) else {
            return false;
        };
        let raw = self.task(task).map_or(&[][..], |task| &task.tags);
        let kept: Vec<_> = raw
            .iter()
            .copied()
            .filter(|other| self.living(*other) != Some(tag))
            .collect();
        self.change_task(task, |task| {
            match (kept.len() < task.tags.len(), is_tagged) {
                (false, true) => {
                    task.tags.push(tag);
                    Some(ChangeKind::Tagged(tag))
                }
                (true, false) => {
                    task.tags = kept;
                    Some(ChangeKind::Untagged(tag))
                }
                _ => None,
            }
        })
    }

    /// Puts a tag in the place of the first one of a task. Without a tag, the
    /// task loses all of them.
    pub fn set_first_tag(&mut self, task: TaskId, to: Option<TagId>) -> bool {
        let Some(old) = self.task(task).map(|task| self.tags_on(task)) else {
            return false;
        };
        let to = to.and_then(|tag| self.living(tag));
        let mut new = Vec::new();
        if let Some(to) = to {
            let rest = old.iter().skip(1).copied().filter(|tag| *tag != to);
            new.extend([to].into_iter().chain(rest));
        }
        self.set_tags(task, &new)
    }

    /// Gives a task exactly these tags, in this order.
    pub fn set_tags(&mut self, id: TaskId, tags: &[TagId]) -> bool {
        let task = self.task(id).filter(|_| self.can_change_task(id));
        let Some(old) = task.map(|task| self.tags_on(task)) else {
            return false;
        };
        let new = self.living_tags(tags);
        if old == new {
            return false;
        }
        for tag in old.iter().filter(|tag| !new.contains(tag)) {
            self.set_tagged(id, *tag, false);
        }
        for tag in new.iter().filter(|tag| !old.contains(tag)) {
            self.set_tagged(id, *tag, true);
        }
        let raw = self.task(id).map_or(&[][..], |task| &task.tags);
        // A tag that was deleted or merged stays on the task as it was put
        // there, so that it returns when that is taken back.
        let mut sorted: Vec<_> = raw
            .iter()
            .copied()
            .map(|tag| (self.living(tag), tag))
            .collect();
        sorted.sort_by_key(|(living, _)| {
            let place = living.and_then(|tag| new.iter().position(|other| *other == tag));
            place.unwrap_or(new.len())
        });
        if let Some(task) = self.tasks.get_mut(id) {
            task.tags = sorted.into_iter().map(|(_, tag)| tag).collect();
        }
        true
    }

    /// Takes back a change of the tags of one task. Tags that it got since then
    /// stay.
    pub fn undo_tagging(&mut self, id: TaskId, before: &[TagId], after: &[TagId]) -> bool {
        let Some(now) = self.task(id).map(|task| self.tags_on(task)) else {
            return false;
        };
        let (before, after) = (self.living_tags(before), self.living_tags(after));
        let kept = before
            .iter()
            .filter(|tag| now.contains(tag) || !after.contains(tag));
        let later = now
            .iter()
            .filter(|tag| !before.contains(tag) && !after.contains(tag));
        let tags: Vec<_> = kept.chain(later).copied().collect();
        self.set_tags(id, &tags)
    }

    /// The name that a tag would get. A name belongs to one tag only.
    pub fn check_tag_rename(&self, id: TagId, name: &str) -> Result<String, NameProblem> {
        self.check_set_up()?;
        let name = check_tag_name(name)?;
        let other = self.living_tag_named(&name).filter(|other| *other != id);
        if other.is_some_and(|other| self.is_tag_used(other)) {
            return Err(NameProblem::Taken);
        }
        Ok(name)
    }

    /// Gives a tag another name everywhere.
    pub fn rename_tag(&mut self, id: TagId, name: &str) -> Result<Option<TagChange>, NameProblem> {
        let name: Arc<str> = self.check_tag_rename(id, name)?.into();
        let other = self.living_tag_named(&name).filter(|other| *other != id);
        let tag = self.tag(id).filter(|tag| tag.fate == Fate::Live);
        let Some(from) = tag.map(|tag| tag.name.clone()) else {
            return Ok(None);
        };
        if from == name {
            return Ok(None);
        }
        let ticket = self.tag_log.names.note(id, from, name.clone());
        if let Some(forgotten) = other {
            self.outname(forgotten, id, ticket);
        }
        self.change_tag(id, |tag| tag.name = name);
        Ok(Some(TagChange::Name(ticket)))
    }

    /// Gives the name of a tag that no task has any more to another one. A
    /// deleted task may still have it, and needs it if the name goes back.
    fn outname(&mut self, forgotten: TagId, by: TagId, name: usize) {
        if let Some(TagChange::Fate(fate)) = self.end_tag(forgotten, Fate::MergedInto(by)) {
            self.tag_log.outnamed.push((name, fate));
        }
    }

    pub fn recolor_tag(&mut self, id: TagId, color: u64) -> Option<TagChange> {
        self.check_set_up().ok()?;
        let from = self.tag(id)?.color;
        if from == color {
            return None;
        }
        let ticket = self.tag_log.colors.note(id, from, color);
        self.change_tag(id, |tag| tag.color = color);
        Some(TagChange::Color(ticket))
    }

    /// Takes a tag off every task.
    pub fn delete_tag(&mut self, id: TagId) -> Option<TagChange> {
        self.end_tag(id, Fate::Deleted)
    }

    /// Every task with the first tag has the second one instead.
    pub fn merge_tags(&mut self, id: TagId, into: TagId) -> Option<TagChange> {
        let is_living = self.living(into) == Some(into);
        (is_living && id != into).then(|| self.end_tag(id, Fate::MergedInto(into)))?
    }

    fn end_tag(&mut self, id: TagId, fate: Fate) -> Option<TagChange> {
        self.check_set_up().ok()?;
        if self.living(id) != Some(id) {
            return None;
        }
        let ticket = self.tag_log.fates.note(id, Fate::Live, fate);
        self.change_tag(id, |tag| tag.fate = fate);
        Some(TagChange::Fate(ticket))
    }

    /// Takes a change back, in any order. Fails for a name that another tag got
    /// in the meantime. A tag that returns to its name being taken joins the
    /// one that has it.
    pub fn undo_tag_change(&mut self, change: TagChange) -> bool {
        match change {
            TagChange::Name(ticket) => {
                let Some(id) = self.tag_log.names.undo(ticket) else {
                    return false;
                };
                let Some(name) = self.tag_log.names.outcome(id) else {
                    return false;
                };
                if self.living(id) == Some(id) {
                    let other = self.living_tag_named(&name).filter(|other| *other != id);
                    if other.is_some_and(|other| self.is_tag_used(other)) {
                        return false;
                    }
                    if let Some(forgotten) = other {
                        self.outname(forgotten, id, ticket);
                    }
                }
                self.change_tag(id, |tag| tag.name = name);
                let mut outnamed = self.tag_log.outnamed.iter();
                if let Some(ix) = outnamed.position(|(of, _)| *of == ticket) {
                    let (_, fate) = self.tag_log.outnamed.remove(ix);
                    self.undo_tag_change(TagChange::Fate(fate));
                }
                true
            }
            TagChange::Color(ticket) => {
                let Some(id) = self.tag_log.colors.undo(ticket) else {
                    return false;
                };
                if let Some(color) = self.tag_log.colors.outcome(id) {
                    self.change_tag(id, |tag| tag.color = color);
                }
                true
            }
            TagChange::Fate(ticket) => {
                let Some(id) = self.tag_log.fates.undo(ticket) else {
                    return false;
                };
                let name = self.tag(id).map(|tag| tag.name.clone());
                let other = name.and_then(|name| self.living_tag_named(&name));
                let fate = other
                    .filter(|other| *other != id)
                    .map_or(Fate::Live, Fate::MergedInto);
                self.change_tag(id, |tag| tag.fate = fate);
                true
            }
        }
    }

    /// Someone else changed a tag. What can still be taken back learns of it.
    pub(crate) fn follow_tag(&mut self, to: &Tag) -> bool {
        let Some(tag) = self.tags.iter_mut().find(|tag| tag.id == to.id) else {
            self.tags.push(to.clone());
            return true;
        };
        if tag == to {
            return false;
        }
        let from = std::mem::replace(tag, to.clone());
        let log = &mut self.tag_log;
        if from.name != to.name && log.names.knows(to.id) {
            log.names.note(to.id, from.name, to.name.clone());
        }
        if from.color != to.color && log.colors.knows(to.id) {
            log.colors.note(to.id, from.color, to.color);
        }
        if from.fate != to.fate && log.fates.knows(to.id) {
            log.fates.note(to.id, from.fate, to.fate);
        }
        true
    }

    fn change_tag(&mut self, id: TagId, change: impl FnOnce(&mut Tag)) {
        if let Some(tag) = self.tags.iter_mut().find(|tag| tag.id == id) {
            change(tag);
        }
    }
}

stored! {
    struct Tag { id, name, color, fate, is_unsent = false } except { is_private = false }
    struct TagLog { names, colors, fates, outnamed }
}

stored! {
    enum Fate { Live, Deleted, MergedInto(it) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    #[test]
    fn a_forgotten_tag_takes_its_new_spelling() {
        let mut workspace = mock::workspace();
        let id = workspace.tag_named("vip").expect("a good name");
        assert!(workspace.set_tagged(TaskId(214), id, true));
        assert_eq!(workspace.tag_named("VIP"), Ok(id));
        assert_eq!(&*workspace.tag(id).expect("it exists").name, "vip");
        assert!(workspace.set_tagged(TaskId(214), id, false));
        assert_eq!(workspace.tag_named("VIP"), Ok(id));
        assert_eq!(&*workspace.tag(id).expect("it exists").name, "VIP");
    }

    const TASK: TaskId = TaskId(220);

    #[test]
    fn a_name_leads_to_one_tag_whatever_its_capitals() {
        let mut workspace = mock::workspace();
        let id = workspace.tag_named("  Rak   baru ").expect("a name");
        assert_eq!(workspace.tag(id).map(|tag| &*tag.name), Some("Rak baru"));
        assert_eq!(workspace.tag_named("rak BARU"), Ok(id));
        assert_eq!(workspace.tag_named(" "), Err(NameProblem::Missing));
        let long = "é".repeat(LONGEST_TAG);
        assert!(workspace.tag_named(&long).is_ok());
        let longer = "é".repeat(LONGEST_TAG + 1);
        assert_eq!(workspace.tag_named(&longer), Err(NameProblem::TooLong));
    }

    #[test]
    fn a_tag_is_offered_while_a_task_has_it() {
        let mut workspace = mock::workspace();
        let tag = workspace.tag_named("Rak").expect("a name");
        let is_offered = |workspace: &Workspace| {
            let mut used = workspace.used_tags().into_iter();
            used.any(|other| other.id == tag)
        };
        assert!(!is_offered(&workspace));
        assert!(workspace.set_tagged(TASK, tag, true));
        assert!(!workspace.set_tagged(TASK, tag, true));
        assert!(is_offered(&workspace));

        let deleted = workspace.delete_task(TASK).expect("it exists");
        assert!(!is_offered(&workspace));
        assert!(workspace.restore_task(&deleted));
        assert!(is_offered(&workspace));
        assert!(workspace.set_tagged(TASK, tag, false));
        assert!(!is_offered(&workspace));
    }

    fn tag_names(workspace: &Workspace, id: TaskId) -> Vec<String> {
        let tags = workspace.tags_on(workspace.task(id).expect("it exists"));
        let names = tags.iter().filter_map(|tag| workspace.tag(*tag));
        names.map(|tag| tag.name.to_string()).collect()
    }

    /// Has both tags below.
    const BOTH: TaskId = TaskId(1046);
    const VENDOR: TagId = TagId(2);
    const DATA: TagId = TagId(5);

    #[test]
    fn a_name_belongs_to_one_tag() {
        let mut workspace = mock::workspace();
        assert_eq!(
            workspace.rename_tag(VENDOR, "data"),
            Err(NameProblem::Taken)
        );
        assert_eq!(workspace.rename_tag(VENDOR, " "), Err(NameProblem::Missing));
        assert_eq!(workspace.rename_tag(VENDOR, "Vendor"), Ok(None));
        // Only the capitals change.
        assert!(matches!(
            workspace.rename_tag(VENDOR, "vendor"),
            Ok(Some(_))
        ));
        assert_eq!(tag_names(&workspace, BOTH), ["vendor", "Data"]);
        // Nobody uses this one any more, so its name is free.
        let old = workspace.tag_named("Mitra").expect("a good name");
        assert!(matches!(workspace.rename_tag(VENDOR, "Mitra"), Ok(Some(_))));
        assert!(workspace.set_tagged(TASK, old, true));
        assert_eq!(tag_names(&workspace, TASK), ["Data", "Mitra"]);
        assert_eq!(workspace.tag_named("mitra"), Ok(VENDOR));
    }

    #[test]
    fn a_merged_tag_counts_once_and_comes_back() {
        let mut workspace = mock::workspace();
        let uses = workspace.tag_uses().len();
        let change = workspace.merge_tags(VENDOR, DATA).expect("two tags");
        assert_eq!(tag_names(&workspace, BOTH), ["Data"]);
        assert_eq!(workspace.tag_uses().len(), uses - 1);
        assert!(workspace.merge_tags(DATA, VENDOR).is_none());
        assert!(workspace.merge_tags(DATA, DATA).is_none());
        // A task that was deleted meanwhile agrees when it returns.
        let deleted = workspace.delete_task(TaskId(209)).expect("it exists");
        assert!(workspace.undo_tag_change(change));
        assert!(!workspace.undo_tag_change(change));
        assert!(workspace.restore_task(&deleted));
        assert_eq!(tag_names(&workspace, TaskId(209)), ["Vendor"]);
        assert_eq!(tag_names(&workspace, BOTH), ["Vendor", "Data"]);
    }

    #[test]
    fn changes_of_tags_are_taken_back_in_any_order() {
        let mut workspace = mock::workspace();
        let before = tag_names(&workspace, BOTH);
        let color = workspace.tag(VENDOR).expect("it exists").color;
        let merged = workspace.merge_tags(VENDOR, DATA).expect("two tags");
        let deleted = workspace.delete_tag(DATA).expect("it exists");
        assert_eq!(tag_names(&workspace, BOTH), [""; 0]);
        assert!(workspace.undo_tag_change(merged));
        assert_eq!(tag_names(&workspace, BOTH), ["Vendor"]);
        let first = workspace.rename_tag(VENDOR, "Mitra").expect("a free name");
        let second = workspace
            .rename_tag(VENDOR, "Rekanan")
            .expect("a free name");
        let painted = workspace.recolor_tag(VENDOR, color + 1).expect("a new one");
        for change in [
            first.expect("changed"),
            second.expect("changed"),
            painted,
            deleted,
        ] {
            assert!(workspace.undo_tag_change(change));
        }
        assert_eq!(tag_names(&workspace, BOTH), before);
        assert_eq!(workspace.tag(VENDOR).expect("it exists").color, color);
    }

    #[test]
    fn a_deleted_tag_returns_into_the_one_that_got_its_name() {
        let mut workspace = mock::workspace();
        let deleted = workspace.delete_tag(VENDOR).expect("it exists");
        let new = workspace.tag_named("vendor").expect("a good name");
        assert_ne!(new, VENDOR);
        workspace.set_tagged(TASK, new, true);
        assert!(workspace.undo_tag_change(deleted));
        assert_eq!(tag_names(&workspace, BOTH), ["vendor", "Data"]);

        let renamed = workspace.rename_tag(DATA, "Angka").expect("a free name");
        let other = workspace.tag_named("Data").expect("a good name");
        workspace.set_tagged(BOTH, other, true);
        assert!(!workspace.undo_tag_change(renamed.expect("changed")));
        assert_eq!(tag_names(&workspace, BOTH), ["vendor", "Angka", "Data"]);
    }

    #[test]
    fn the_first_tag_gives_way_to_another() {
        let mut workspace = mock::workspace();
        let hukum = TagId(3);
        assert!(workspace.set_first_tag(BOTH, Some(hukum)));
        assert_eq!(tag_names(&workspace, BOTH), ["Hukum", "Data"]);
        assert!(workspace.set_first_tag(BOTH, Some(DATA)));
        assert_eq!(tag_names(&workspace, BOTH), ["Data"]);
        assert!(!workspace.set_first_tag(BOTH, Some(DATA)));
        assert!(workspace.set_first_tag(BOTH, None));
        assert_eq!(tag_names(&workspace, BOTH), [""; 0]);
        assert!(workspace.set_tags(BOTH, &[VENDOR, DATA]));
        assert_eq!(tag_names(&workspace, BOTH), ["Vendor", "Data"]);
    }

    #[test]
    fn an_unknown_tag_changes_nothing() {
        let mut workspace = mock::workspace();
        assert!(!workspace.set_tagged(TASK, TagId(999), true));
    }
}
