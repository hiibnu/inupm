//! Puts projects with their statuses and fields, and tags, on the screen. What
//! was deleted stays there with its end, so that a history can name it.

use std::collections::HashMap;

use inupm_protocol as wire;

use super::{
    convert, convert_tasks,
    view::View,
    write::{put, put_text},
};
use crate::{Project, ProjectId, Workspace, tags::Fate};

pub(super) fn write_projects(screen: &mut Workspace, view: &View) -> bool {
    // The private one goes last.
    let mut wanted: Vec<_> = view.projects.iter().collect();
    wanted.sort_by_key(|(_, project)| project.is_private);
    let shown = screen.projects.iter().map(|it| it.id);
    let mut is_changed = !shown.eq(wanted.iter().map(|(id, _)| **id));
    if is_changed {
        let known = screen.projects.drain(..);
        let mut known: HashMap<_, _> = known.map(|it| (it.id, it)).collect();
        for (id, _) in &wanted {
            let project = known.remove(id);
            let project = project.unwrap_or_else(|| Project::new(**id, "", ""));
            screen.projects.push(project);
        }
        let is_known = |id: &ProjectId| view.projects.contains_key(id);
        let setup = &mut screen.setup;
        setup.stages.items.retain(|it| is_known(&it.project));
        setup.fields.items.retain(|it| is_known(&it.project));
        setup.templates.items.retain(|it| is_known(&it.project));
    }
    for (shown, (_, project)) in screen.projects.iter_mut().zip(&wanted) {
        is_changed |= put_text(&mut shown.name, &project.name);
        is_changed |= put_text(&mut shown.prefix, &project.prefix);
        is_changed |= put(&mut shown.keeper, project.is_private.then_some(view.me));
        is_changed |= put(&mut shown.is_archived, project.is_archived);
        is_changed |= put(&mut shown.is_restricted, project.is_restricted);
        is_changed |= put(&mut shown.members, convert::people(&project.members));
        let facts = convert_tasks::project_facts(&project.facts);
        is_changed |= put(&mut shown.facts, facts);
    }
    for (id, project) in &view.projects {
        is_changed |= write_parts(screen, *id, project);
        let known = view.templates.values();
        let known = known.filter(|it| it.project == project.id);
        let known: Vec<_> = known.map(|it| convert_tasks::template(it)).collect();
        is_changed |= screen.follow_templates(*id, &known);
    }
    is_changed
}

fn write_parts(screen: &mut Workspace, id: ProjectId, project: &wire::Project) -> bool {
    let stages = project.stages.iter().map(|it| convert::stage(it, id));
    let stages: Vec<_> = stages.collect();
    let is_changed = screen.follow_stages(id, &stages);
    let fields = project.fields.iter();
    let fields: Vec<_> = fields
        .filter_map(|it| convert_tasks::field(it, id))
        .collect();
    screen.follow_fields(id, &fields) || is_changed
}

pub(super) fn write_tags(screen: &mut Workspace, view: &View) -> bool {
    let mut is_changed = false;
    for tag in view.tags.values() {
        is_changed |= screen.follow_tag(&convert_tasks::tag(tag));
    }
    // Filters and drafts of this device may still name the other one.
    let renamed = |id: u64| {
        let id = wire::TagId::new(id).filter(|id| !view.tags.contains_key(id))?;
        let to = view.tag_id(id);
        (to != id).then_some(to)
    };
    for tag in &mut screen.tags {
        if let Some(to) = renamed(tag.id.0) {
            is_changed |= put(&mut tag.fate, Fate::MergedInto(to.into()));
            is_changed |= put(&mut tag.is_unsent, false);
        }
    }
    let count = screen.tags.len();
    screen.tags.retain(|tag| {
        let id = wire::TagId::new(tag.id.0);
        tag.is_unsent
            || renamed(tag.id.0).is_some()
            || id.is_some_and(|id| view.tags.contains_key(&id))
    });
    is_changed || screen.tags.len() != count
}
