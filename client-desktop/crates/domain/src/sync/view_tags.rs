//! What commands about tags do in a view, and what a tag means by now.

use std::sync::Arc;

use inupm_protocol as wire;
use wire::{Command, TagFate};

use super::view::View;
use crate::TaskId;

impl View {
    /// Tells whether the command is about tags.
    pub(super) fn apply_tags(&mut self, command: &Command) -> bool {
        match command {
            Command::CreateTag {
                id,
                name,
                color,
                private_in,
            } => self.create_tag(*id, name, *color, *private_in),
            Command::MergeTag { tag, into } => {
                let (tag, into) = (self.tag_id(*tag), self.tag_id(*into));
                let is_living = |id| self.meant_tag(id) == Some(id);
                if tag != into && is_living(tag) && is_living(into) {
                    self.set_fate(tag, Some(TagFate::MergedInto { tag: into }));
                }
            }
            Command::DeleteTag { tag } => {
                let tag = self.tag_id(*tag);
                if self.meant_tag(tag) == Some(tag) {
                    self.set_fate(tag, Some(TagFate::Deleted));
                }
            }
            Command::RestoreTag { tag, from } => {
                self.restore_tag(self.tag_id(*tag), from.map(|it| self.tag_id(it)));
            }
            Command::TagTask {
                task,
                tag,
                is_on,
                before,
            } => self.tag_task((*task).into(), *tag, *is_on, *before),
            _ => return false,
        }
        true
    }

    /// The ID that a tag has on the server.
    pub fn tag_id(&self, id: wire::TagId) -> wire::TagId {
        let mut id = id;
        for _ in 0..=self.tag_aliases.len() {
            match self.tag_aliases.get(&id) {
                Some(other) if *other != id => id = *other,
                _ => break,
            }
        }
        id
    }

    /// The living tag that one means by now.
    pub fn meant_tag(&self, id: wire::TagId) -> Option<wire::TagId> {
        let mut id = self.tag_id(id);
        for _ in 0..self.tags.len() {
            match self.tags.get(&id)?.fate {
                None => return Some(id),
                Some(TagFate::MergedInto { tag }) => id = tag,
                Some(TagFate::Deleted | TagFate::Unknown) => return None,
            }
        }
        None
    }

    /// What the tags of a task mean, each once.
    pub fn meant_tags(&self, raw: &[wire::TagId]) -> Vec<wire::TagId> {
        let mut meant = Vec::with_capacity(raw.len());
        for tag in raw.iter().filter_map(|id| self.meant_tag(*id)) {
            if !meant.contains(&tag) {
                meant.push(tag);
            }
        }
        meant
    }

    /// The living tag with a name, a shared one before a private one.
    pub(super) fn tag_called(&self, name: &str, except: wire::TagId) -> Option<wire::TagId> {
        let name = name.to_lowercase();
        let living = self.tags.values().filter(|it| it.fate.is_none());
        let same = living.filter(|it| it.id != except && it.name.to_lowercase() == name);
        let found = same.min_by_key(|it| (it.private_in.is_some(), it.id));
        found.map(|it| it.id)
    }

    pub(super) fn set_fate(&mut self, id: wire::TagId, fate: Option<TagFate>) {
        if let Some(tag) = self.tags.get_mut(&id) {
            Arc::make_mut(tag).fate = fate;
        }
    }

    pub(super) fn create_tag(
        &mut self,
        id: wire::TagId,
        name: &str,
        color: u64,
        private_in: Option<wire::ProjectId>,
    ) {
        let own = self.tag_id(id);
        let known = self.tags.contains_key(&own).then_some(own);
        if let Some(there) = known.or_else(|| self.tag_called(name, own)) {
            if private_in.is_none() {
                self.share_tag(there);
            }
            if there != id {
                self.tag_aliases.insert(id, there);
            }
            return;
        }
        let tag = wire::Tag {
            id: own,
            name: name.to_owned(),
            color,
            private_in,
            fate: None,
        };
        self.tags.insert(own, Arc::new(tag));
    }

    pub(super) fn share_tag(&mut self, id: wire::TagId) {
        if let Some(tag) = self.tags.get_mut(&id).filter(|it| it.private_in.is_some()) {
            Arc::make_mut(tag).private_in = None;
        }
    }

    pub(super) fn restore_tag(&mut self, id: wire::TagId, from: Option<wire::TagId>) {
        let Some(tag) = self.tags.get(&id) else {
            return;
        };
        let was = match from {
            Some(tag) => TagFate::MergedInto { tag },
            None => TagFate::Deleted,
        };
        if tag.fate != Some(was) {
            return;
        }
        let holder = self.tag_called(&tag.name, id);
        let fate = holder.map(|tag| TagFate::MergedInto { tag });
        self.set_fate(id, fate);
    }

    pub(super) fn tag_task(
        &mut self,
        id: TaskId,
        tag: wire::TagId,
        is_on: bool,
        before: Option<wire::TagId>,
    ) {
        let own = self.tag_id(tag);
        let meant = self.meant_tag(own);
        let is_kept = self
            .tags
            .get(&own)
            .is_some_and(|it| it.private_in.is_some());
        let Some(task) = self.tasks.get(&id) else {
            return;
        };
        let is_shared = !self.is_private(task.project);
        let mut tags = task.details.tags.clone();
        if !is_on {
            // A private one that was put on a shared task stands there as what
            // it means.
            tags.retain(|it| *it != own && !(is_kept && Some(*it) == meant));
        } else if let Some(meant) = meant {
            let tag = if is_shared && is_kept { meant } else { own };
            let is_there = tags.contains(&tag);
            if is_there && before.is_none() {
                return;
            }
            tags.retain(|it| *it != tag);
            let before = before.map(|it| self.tag_id(it));
            let place = tags.iter().position(|it| Some(*it) == before);
            tags.insert(place.unwrap_or(tags.len()), tag);
            if is_shared && is_kept {
                self.share_tag(meant);
            }
        }
        if let Some(task) = self.task_mut(id) {
            task.details.tags = tags;
        }
    }
}
