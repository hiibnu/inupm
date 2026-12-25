//! How the pages of one window looked.

use inupm_domain::{Scope, Workspace};
use inupm_ui::{Chosen, Sight};

use super::{PARTS, is_scope_there, is_there, lines, push};
use crate::shell::{
    Place,
    returning::{Look, RECENT},
};

/// What an extra window keeps besides its own scroll position. The main window
/// has the same in lines of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub looks: Vec<(Scope, Look)>,
    pub pages: Vec<(Place, Chosen)>,
    pub sights: Vec<(Place, Vec<Sight>)>,
}

impl Kept {
    /// Takes over a line, and leaves out what makes no sense.
    pub fn read(&mut self, name: &str, words: &[&str]) {
        match name {
            "apart-tasks" => add(&mut self.looks, lines::read_look(words)),
            "apart-page" => add(&mut self.pages, lines::read_page(words)),
            "apart-side-at" => add_sight(&mut self.sights, lines::read_place_sight(words)),
            _ => {}
        }
    }

    pub fn write(&self) -> impl Iterator<Item = (&'static str, String)> {
        let looks = self.looks.iter();
        let looks = looks.map(|(scope, look)| ("apart-tasks", lines::write_look(*scope, look)));
        let pages = self.pages.iter();
        let pages = pages.filter_map(|(place, chosen)| lines::write_page(*place, chosen));
        let sights = self.sights.iter();
        let sights = sights.flat_map(|(place, sights)| lines::write_sights(*place, sights));
        looks
            .chain(pages.map(|line| ("apart-page", line)))
            .chain(sights.map(|line| ("apart-side-at", line)))
    }

    /// Without the pages that are gone.
    pub fn living(mut self, data: &Workspace) -> Self {
        self.looks.retain(|(scope, _)| is_scope_there(*scope, data));
        self.pages.retain(|(place, _)| is_there(*place, data));
        self.sights.retain(|(place, _)| is_there(*place, data));
        self
    }
}

/// The first line about something counts. A second one would come back after
/// someone reset the first.
pub fn add<K: PartialEq, V>(all: &mut Vec<(K, V)>, next: Option<(K, V)>) {
    let next = next.filter(|(key, _)| all.iter().all(|(known, _)| known != key));
    push(all, RECENT, next);
}

pub fn add_sight(all: &mut Vec<(Place, Vec<Sight>)>, line: Option<(Place, Sight)>) {
    let Some((place, sight)) = line else {
        return;
    };
    match all.iter_mut().find(|(it, _)| *it == place) {
        Some((_, sights)) => push(sights, PARTS, Some(sight)),
        None => push(all, RECENT, Some((place, vec![sight]))),
    }
}
