//! Finds what this person changed about projects, their statuses and fields, and
//! about tags.

use inupm_protocol as wire;
use wire::{
    Command, FieldTrait, LabelField, NewField, NewProject, NewStage, ProjectField, StageField,
    TagFate,
};

use super::{convert_tasks as convert, diff::Diff, facts::Fact, order};
use crate::{Field, MemberId, Project, ProjectId, Tag, TagId, Workspace, tags::Fate};

impl Diff<'_> {
    pub(super) fn projects(&mut self, screen: &Workspace) {
        for project in &screen.projects {
            let Some(id) = project.id.on_wire() else {
                continue;
            };
            if !self.view.projects.contains_key(&project.id) {
                self.push(Command::CreateProject(NewProject {
                    id,
                    name: project.name.to_string(),
                    prefix: project.prefix.to_string(),
                }));
            }
            let Some(known) = self.view.projects.get(&project.id) else {
                continue;
            };
            let (is_closed, name) = (known.is_archived, known.name.clone());
            let facts = convert::changed_facts(&project.facts, &known.facts);
            if is_closed && !project.is_archived {
                self.archive(id, false);
            }
            if *project.name != *name {
                let value = project.name.to_string();
                self.set_fact(Fact::Project {
                    project: id,
                    value: ProjectField::Name { value },
                });
            }
            for value in facts {
                self.set_fact(Fact::Project { project: id, value });
            }
            self.project_members(screen, project, id);
            self.stages(screen, project);
            self.fields(screen, project);
        }
    }

    /// Whoever comes sees it before others stop seeing it, and whoever goes away
    /// by themselves goes last. Somebody who left the workspace stays in it.
    fn project_members(&mut self, screen: &Workspace, project: &Project, id: wire::ProjectId) {
        let Some(known) = self.view.projects.get(&project.id) else {
            return;
        };
        let (was_restricted, known) = (known.is_restricted, known.members.clone());
        let set = |member, is_in| Command::SetProjectMember {
            project: id,
            member,
            is_in,
        };
        let came = project.members.iter().filter_map(|it| it.on_wire());
        for member in came.filter(|it| !known.contains(it)) {
            self.push(set(member, true));
        }
        if project.is_restricted != was_restricted {
            let is_restricted = project.is_restricted;
            self.set_fact(Fact::Project {
                project: id,
                value: ProjectField::Restricted { is_restricted },
            });
        }
        let is_gone = |it: &wire::MemberId| {
            let it = MemberId::from(*it);
            screen.is_active(it) && !project.members.contains(&it)
        };
        let mut gone: Vec<_> = known.into_iter().filter(is_gone).collect();
        gone.sort_by_key(|it| it.get() == self.view.me.0);
        for member in gone {
            self.push(set(member, false));
        }
    }

    fn archive(&mut self, project: wire::ProjectId, is_archived: bool) {
        self.set_fact(Fact::Project {
            project,
            value: ProjectField::Archived { is_archived },
        });
    }

    fn stages(&mut self, screen: &Workspace, project: &Project) {
        let Some(id) = project.id.on_wire() else {
            return;
        };
        let mut after = None;
        for stage in screen.stages(project.id) {
            let Some(stage_id) = stage.id.on_wire() else {
                continue;
            };
            if self.view.stage(stage_id).is_none() {
                if self.bin.part(stage_id.get()).is_some() {
                    self.stages_back.insert(stage.id);
                    self.push(Command::RestoreStage { stage: stage_id });
                } else if let Some(name) = &stage.name {
                    self.push(Command::AddStage(NewStage {
                        id: stage_id,
                        project: id,
                        kind: convert::wire_kind(stage.kind),
                        name: name.to_string(),
                        color: stage.color,
                        after,
                    }));
                }
            }
            let Some(known) = self.view.stage(stage_id).cloned() else {
                continue;
            };
            after = Some(stage_id);
            if stage.name.as_deref() != known.name.as_deref() {
                let value = stage.name.as_deref().map(str::to_owned);
                self.set_fact(Fact::Stage {
                    stage: stage_id,
                    value: StageField::Name { value },
                });
            }
            if stage.color != known.color {
                let value = stage.color;
                self.set_fact(Fact::Stage {
                    stage: stage_id,
                    value: StageField::Color { value },
                });
            }
        }
        let Some(known) = self.view.projects.get(&project.id) else {
            return;
        };
        // What returned goes to where the server kept its place.
        let shown = screen.stages(project.id).map(|it| it.id);
        let shown = shown.filter(|it| !self.stages_back.contains(it));
        let shown: Vec<_> = shown.map(|it| it.0).collect();
        let now: Vec<_> = known.stages.iter().map(|it| it.id).collect();
        for (stage, after) in placed(&now, &shown, wire::StageId::get) {
            self.push(Command::PlaceStage { stage, after });
        }
    }

    fn fields(&mut self, screen: &Workspace, project: &Project) {
        let Some(id) = project.id.on_wire() else {
            return;
        };
        let mut returned = Vec::new();
        for field in screen.fields(project.id) {
            let Some(field_id) = field.id.on_wire() else {
                continue;
            };
            if self.view.known_field(field_id).is_none() {
                if self.bin.part(field_id.get()).is_some() {
                    returned.push(field_id.get());
                    self.push(Command::RestoreField { field: field_id });
                } else {
                    let options = field.options().filter_map(convert::new_option);
                    self.push(Command::AddField(NewField {
                        id: field_id,
                        project: id,
                        name: field.name.to_string(),
                        kind: convert::wire_field_kind(field.kind),
                        is_shown: field.is_shown,
                        options: options.collect(),
                    }));
                }
            }
            let Some(known) = self.view.known_field(field_id).cloned() else {
                continue;
            };
            if *field.name != *known.name {
                let value = field.name.to_string();
                self.set_fact(Fact::Field {
                    field: field_id,
                    value: FieldTrait::Name { value },
                });
            }
            if field.is_shown != known.is_shown {
                let is_shown = field.is_shown;
                self.set_fact(Fact::Field {
                    field: field_id,
                    value: FieldTrait::Shown { is_shown },
                });
            }
            self.options(field, &known);
        }
        let Some(known) = self.view.projects.get(&project.id) else {
            return;
        };
        let shown = screen.fields(project.id).map(|it| it.id.0);
        let shown: Vec<_> = shown.filter(|id| !returned.contains(id)).collect();
        let now: Vec<_> = known.fields.iter().map(|it| it.id).collect();
        for (field, after) in placed(&now, &shown, wire::FieldId::get) {
            self.push(Command::PlaceField { field, after });
        }
    }

    fn options(&mut self, field: &Field, known: &wire::Field) {
        for option in field.options() {
            let Some(id) = option.id.on_wire() else {
                continue;
            };
            if known.options.iter().all(|it| it.id != id) {
                if self.bin.part(id.get()).is_some() {
                    self.push(Command::RestoreOption { option: id });
                } else if let Some(option) = convert::new_option(option) {
                    let field = known.id;
                    self.push(Command::AddOption { field, option });
                }
            }
            let Some(known) = self.view.option(id).cloned() else {
                continue;
            };
            if *option.name != *known.name {
                let value = option.name.to_string();
                self.set_fact(Fact::Option {
                    option: id,
                    value: LabelField::Name { value },
                });
            }
            if option.color != known.color {
                let value = option.color;
                self.set_fact(Fact::Option {
                    option: id,
                    value: LabelField::Color { value },
                });
            }
        }
        for known in &known.options {
            if field.options().all(|it| it.id.0 != known.id.get()) {
                self.push(Command::DeleteOption { option: known.id });
            }
        }
    }

    /// Goes last, because the tasks move away first, and a project that is put
    /// away takes no changes.
    pub(super) fn deleted_parts(&mut self, screen: &Workspace) {
        for project in &screen.projects {
            let Some(known) = self.view.projects.get(&project.id).cloned() else {
                continue;
            };
            for stage in &known.stages {
                let id = stage.id.into();
                if screen.is_stage_live(id) || screen.stage(id).is_none() {
                    continue;
                }
                if let Some(into) = screen.living_stage(id).on_wire() {
                    self.push(Command::DeleteStage {
                        stage: stage.id,
                        into,
                    });
                }
            }
            for field in &known.fields {
                let id = field.id.into();
                if screen.field(id).is_some() && !screen.is_field_live(id) {
                    self.push(Command::DeleteField { field: field.id });
                }
            }
        }
        for tag in screen.tags.iter().filter(|it| it.fate == Fate::Deleted) {
            let id = tag.id.on_wire();
            if let Some(id) = id.filter(|id| self.is_living(*id)) {
                self.push(Command::DeleteTag { tag: id });
            }
        }
        for project in &screen.projects {
            let known = self.view.projects.get(&project.id);
            let is_closed = known.is_none_or(|it| it.is_archived);
            if let Some(id) = project
                .id
                .on_wire()
                .filter(|_| !is_closed && project.is_archived)
            {
                self.archive(id, true);
            }
        }
    }

    // Tags

    fn is_living(&self, id: wire::TagId) -> bool {
        let tag = self.view.tags.get(&id);
        tag.is_some_and(|it| it.fate.is_none())
    }

    /// One takes a name only after the other one let go of it.
    pub(super) fn tags(&mut self, screen: &Workspace) {
        for tag in &screen.tags {
            let id = tag.id.on_wire();
            if let (Some(id), Fate::MergedInto(_)) = (id, tag.fate)
                && self.is_living(id)
            {
                self.merge(screen, tag, id);
            }
        }
        self.labels(screen);
        let mut is_any = false;
        for tag in &screen.tags {
            let Some(id) = tag.id.on_wire() else {
                continue;
            };
            let Some(fate) = self.view.tags.get(&id).and_then(|it| it.fate) else {
                continue;
            };
            if tag.fate == convert::fate(Some(fate)) {
                continue;
            }
            let from = match fate {
                TagFate::MergedInto { tag } => Some(tag),
                TagFate::Deleted | TagFate::Unknown => None,
            };
            is_any = true;
            self.push(Command::RestoreTag { tag: id, from });
            if let Fate::MergedInto(_) = tag.fate
                && self.is_living(id)
            {
                self.merge(screen, tag, id);
            }
        }
        if is_any {
            self.labels(screen);
        }
    }

    fn merge(&mut self, screen: &Workspace, tag: &Tag, id: wire::TagId) {
        let into = screen.living(tag.id);
        // What it was merged into may be deleted by now.
        let Some(into) = into.and_then(|into| self.known_tag(screen, into, None)) else {
            return;
        };
        if into != id {
            self.push(Command::MergeTag { tag: id, into });
        }
    }

    fn labels(&mut self, screen: &Workspace) {
        for tag in screen.tags.iter().filter(|it| it.fate == Fate::Live) {
            let Some(id) = tag.id.on_wire() else {
                continue;
            };
            let Some(known) = self.view.tags.get(&id).filter(|it| it.fate.is_none()) else {
                continue;
            };
            let (name, color) = (known.name.clone(), known.color);
            if *tag.name != *name {
                let value = tag.name.to_string();
                self.set_fact(Fact::Tag {
                    tag: id,
                    value: LabelField::Name { value },
                });
            }
            if tag.color != color {
                let value = tag.color;
                self.set_fact(Fact::Tag {
                    tag: id,
                    value: LabelField::Color { value },
                });
            }
        }
    }

    /// The living tag of the server that one on the screen stands for. It is
    /// made right before it is needed.
    pub(super) fn known_tag(
        &mut self,
        screen: &Workspace,
        id: TagId,
        private_in: Option<ProjectId>,
    ) -> Option<wire::TagId> {
        let wire_id = id.on_wire()?;
        let is_known = |diff: &Self| diff.view.tags.contains_key(&diff.view.tag_id(wire_id));
        if !is_known(self) {
            let tag = screen.tag(id)?;
            self.push(Command::CreateTag {
                id: wire_id,
                name: tag.name.to_string(),
                color: tag.color,
                private_in: private_in.and_then(ProjectId::on_wire),
            });
        }
        self.view.meant_tag(wire_id)
    }
}

/// The fewest moves to the order on the screen, each with what it stands after.
fn placed<T: Copy + Eq + std::hash::Hash>(
    now: &[T],
    shown: &[u64],
    get: impl Fn(T) -> u64,
) -> Vec<(T, Option<T>)> {
    let now: Vec<_> = now
        .iter()
        .copied()
        .filter(|it| shown.contains(&get(*it)))
        .collect();
    let wanted: Vec<_> = shown
        .iter()
        .filter_map(|id| now.iter().copied().find(|it| get(*it) == *id))
        .collect();
    let moves = order::moves(&now, &wanted, |_| false).into_iter();
    moves
        .map(|ix| (wanted[ix], ix.checked_sub(1).map(|ix| wanted[ix])))
        .collect()
}
