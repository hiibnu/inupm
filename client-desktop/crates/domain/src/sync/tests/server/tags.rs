//! Section 34: tags.

use inupm_protocol::{LabelField, ReplacedTag, Tag, TagFate, TagId};

use super::{work::*, *};

impl Data {
    pub(super) fn tag_record(&self, id: TagId) -> Option<Tag> {
        let row = self.work.tags.get(&id)?;
        let keeper = row.keeper;
        let mut own = self.projects.values();
        let own = own.find(|it| keeper.is_some() && it.1 == keeper);
        Some(Tag {
            private_in: own.map(|it| it.0.id),
            ..row.it.clone()
        })
    }

    pub(super) fn tag_keys(&self, scope: Scope) -> Vec<RecordKey> {
        let ids = self.work.tags.keys().copied();
        let ids = ids.filter(|id| self.tag_scope(*id) == scope);
        ids.map(|id| RecordKey::Tag { id }).collect()
    }

    pub(super) fn tag_scope(&self, id: TagId) -> Scope {
        let own = self.tag_record(id).and_then(|it| it.private_in);
        own.map_or(Scope::Workspace, |id| Scope::Project { id })
    }

    pub(super) fn sees_tag(&self, me: MemberId, id: TagId) -> bool {
        let row = self.work.tags.get(&id);
        row.is_some_and(|it| it.keeper.is_none_or(|keeper| keeper == me))
    }

    /// The tag of a command, for whoever sees it.
    pub(super) fn tag(&self, by: MemberId, id: TagId) -> Outcomes<TagId> {
        let id = self.work.named(id);
        let is_seen = self.sees_tag(by, id);
        is_seen.then_some(id).ok_or(Unavailable)
    }

    pub(super) fn own_tag(&self, by: MemberId, id: TagId) -> Outcomes<TagId> {
        if self.is_guest(by) {
            return Err(Unavailable);
        }
        self.tag(by, id)
    }

    pub(super) fn note_tag(&mut self, id: TagId, before: Option<Scope>) {
        let scope = Some(self.tag_scope(id));
        self.note(RecordKey::Tag { id }, before.or(scope), scope);
    }

    pub(super) fn living_tags(&self, name: &str) -> Vec<(TagId, Option<MemberId>)> {
        let rows = self.work.tags.iter();
        let rows = rows.filter(|(_, it)| it.it.fate.is_none());
        let rows = rows.filter(|(_, it)| is_same_name(&it.it.name, name));
        rows.map(|(id, it)| (*id, it.keeper)).collect()
    }

    /// Nobody ever sees two living tags with one name.
    pub(super) fn settle_name(&mut self, name: &str) {
        let living = self.living_tags(name);
        let shared = living.iter().find(|it| it.1.is_none());
        if let Some((shared, _)) = shared.copied() {
            for (id, _) in living.into_iter().filter(|it| it.1.is_some()) {
                let row = self.work.tags.get_mut(&id).expect("it");
                row.it.fate = Some(TagFate::MergedInto { tag: shared });
                self.note_tag(id, None);
            }
            return;
        }
        let rows = self.work.tags.iter();
        let back = rows.filter(|(_, it)| {
            let Some(TagFate::MergedInto { tag }) = it.it.fate else {
                return false;
            };
            let into = &self.work.tags[&tag];
            it.keeper.is_some()
                && is_same_name(&it.it.name, name)
                && into.keeper.is_none()
                && !(into.it.fate.is_none() && is_same_name(&into.it.name, name))
        });
        let back: Vec<_> = back.map(|(id, it)| (*id, it.keeper)).collect();
        let mut seen = Vec::new();
        for (id, keeper) in back {
            // One person never gets the same name twice.
            if !seen.contains(&keeper) {
                seen.push(keeper);
                self.work.tags.get_mut(&id).expect("it").it.fate = None;
                self.note_tag(id, None);
            }
        }
    }

    pub(super) fn share_tag(&mut self, id: TagId) {
        let before = self.tag_scope(id);
        let row = self.work.tags.get_mut(&id).expect("it");
        if row.keeper.take().is_some() {
            let name = row.it.name.clone();
            self.note_tag(id, Some(before));
            self.settle_name(&name);
        }
    }

    pub(super) fn create_tag(
        &mut self,
        by: MemberId,
        id: TagId,
        typed: &str,
        color: u64,
        private_in: Option<ProjectId>,
    ) -> Outcomes {
        let name = name(typed)?;
        let keeper = match private_in {
            Some(project) => {
                let known = self.projects.get(&project).ok_or(Unavailable)?;
                Some(known.1.filter(|it| *it == by).ok_or(Unavailable)?)
            }
            None => None,
        };
        if self.is_guest(by) || self.work.tags.contains_key(&id) {
            return Err(Unavailable);
        }
        let living = self.living_tags(&name);
        let shared = living.iter().find(|it| it.1.is_none());
        let own = living.iter().find(|it| it.1 == Some(by));
        if let Some((there, _)) = shared.or(own).copied() {
            if keeper.is_none() {
                self.share_tag(there);
            }
            let batch = self.work.batch.expect("it runs");
            let pair = ReplacedTag {
                from: id,
                to: there,
            };
            self.work.replaced.push((batch, pair));
            return Ok(());
        }
        let it = Tag {
            id,
            name: name.clone(),
            color,
            private_in: None,
            fate: None,
        };
        self.work.tags.insert(id, TagRow { it, keeper });
        self.note_tag(id, None);
        self.settle_name(&name);
        Ok(())
    }

    pub(super) fn change_tag(
        &mut self,
        by: MemberId,
        id: TagId,
        to: &LabelField,
        only_if: Option<&LabelField>,
    ) -> Outcomes {
        let to = label(to, only_if)?;
        let id = self.own_tag(by, id)?;
        let row = &self.work.tags[&id];
        if row.it.fate.is_some() {
            return Err(Unavailable);
        }
        let now = label_now(&to, &row.it.name, row.it.color);
        if let LabelField::Name { value } = &to {
            let mut others = self.living_tags(value).into_iter();
            if others.any(|(other, _)| other != id && self.sees_tag(by, other)) {
                return Err(TAKEN);
            }
        }
        if goes(&now, &to, only_if) {
            let row = &mut self.work.tags.get_mut(&id).expect("it").it;
            put_label(to.clone(), &mut row.name, &mut row.color);
            self.note_tag(id, None);
            if let (LabelField::Name { value: now }, LabelField::Name { value: to }) = (now, to) {
                self.settle_name(&now);
                self.settle_name(&to);
            }
        }
        Ok(())
    }

    pub(super) fn set_fate(&mut self, id: TagId, fate: Option<TagFate>) {
        let row = &mut self.work.tags.get_mut(&id).expect("it").it;
        row.fate = fate;
        let name = row.name.clone();
        self.note_tag(id, None);
        self.settle_name(&name);
    }

    pub(super) fn merge_tag(&mut self, by: MemberId, id: TagId, into: TagId) -> Outcomes {
        let (id, into) = (self.own_tag(by, id)?, self.own_tag(by, into)?);
        if id == into {
            return Err(Invalid);
        }
        let (one, other) = (&self.work.tags[&id], &self.work.tags[&into]);
        if one.it.fate == Some(TagFate::MergedInto { tag: into }) {
            return Ok(());
        }
        let is_hidden = one.keeper.is_none() && other.keeper.is_some();
        if one.it.fate.is_some() || other.it.fate.is_some() || is_hidden {
            return Err(Unavailable);
        }
        self.set_fate(id, Some(TagFate::MergedInto { tag: into }));
        Ok(())
    }

    pub(super) fn delete_tag(&mut self, by: MemberId, id: TagId) -> Outcomes {
        let id = self.own_tag(by, id)?;
        match self.work.tags[&id].it.fate {
            None => self.set_fate(id, Some(TagFate::Deleted)),
            Some(TagFate::Deleted) => {}
            Some(_) => return Err(Unavailable),
        }
        Ok(())
    }

    pub(super) fn restore_tag(&mut self, by: MemberId, id: TagId, from: Option<TagId>) -> Outcomes {
        let id = self.own_tag(by, id)?;
        let was = match from {
            Some(from) => TagFate::MergedInto {
                tag: self.work.named(from),
            },
            None => TagFate::Deleted,
        };
        let row = &self.work.tags[&id];
        if row.it.fate != Some(was) {
            return Ok(());
        }
        let keeper = row.keeper;
        let holders = self.living_tags(&row.it.name);
        let holders = holders.iter().filter(|(other, whose)| {
            // A shared one is not told apart from the private one of someone.
            *other != id && (whose.is_none() || *whose == keeper)
        });
        let holder = holders.min_by_key(|it| (it.1.is_some(), it.0));
        let fate = holder.map(|it| TagFate::MergedInto { tag: it.0 });
        self.set_fate(id, fate);
        Ok(())
    }
}
