//! What this person changed last, so that whoever takes it back never
//! overwrites what someone else decided since.

use inupm_protocol as wire;
use serde::{Deserialize, Serialize};
use wire::{ChannelField, TaskField};

use super::facts::Fact;

/// Older changes can still be taken back, but then nobody asks whether someone
/// else changed the same meanwhile.
const MOST: usize = 500;

/// How many steps back are known for one field.
const MOST_STEPS: usize = 10;

/// A value that this person replaced in a field of a task, and what the field
/// says since then by their own hand. Whoever goes back exactly wants to take
/// that back, not to decide again. A field that was changed several times has
/// one of these for each value, all with the same `after`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Own {
    pub task: wire::TaskId,
    pub before: TaskField,
    pub after: TaskField,
    /// What someone else made of `before` while the change was still on its
    /// way. Whoever takes the change back gets this.
    #[serde(default)]
    pub instead: Option<TaskField>,
}

/// The same for something that is set about a channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OwnSetting {
    pub conversation: wire::ConversationId,
    pub before: ChannelField,
    pub after: ChannelField,
}

/// The same for a [`Fact`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OwnFact {
    pub before: Fact,
    pub after: Fact,
    #[serde(default)]
    pub instead: Option<Fact>,
}

pub(super) trait Change {
    type Value: Clone + PartialEq;

    /// Whether both are about the same field.
    fn is_like(&self, other: &Self) -> bool;
    fn before(&self) -> &Self::Value;
    fn after(&mut self) -> &mut Self::Value;
    fn instead(&mut self) -> Option<Self::Value>;
}

impl Change for Own {
    type Value = TaskField;

    fn is_like(&self, other: &Self) -> bool {
        self.task == other.task && self.after.is_same_field(&other.after)
    }

    fn before(&self) -> &TaskField {
        &self.before
    }

    fn after(&mut self) -> &mut TaskField {
        &mut self.after
    }

    fn instead(&mut self) -> Option<TaskField> {
        self.instead.take()
    }
}

impl Change for OwnSetting {
    type Value = ChannelField;

    fn is_like(&self, other: &Self) -> bool {
        self.conversation == other.conversation && self.after.is_same_field(&other.after)
    }

    fn before(&self) -> &ChannelField {
        &self.before
    }

    fn after(&mut self) -> &mut ChannelField {
        &mut self.after
    }

    fn instead(&mut self) -> Option<ChannelField> {
        None
    }
}

impl Change for OwnFact {
    type Value = Fact;

    fn is_like(&self, other: &Self) -> bool {
        self.after.is_same_thing(&other.after)
    }

    fn before(&self) -> &Fact {
        &self.before
    }

    fn after(&mut self) -> &mut Fact {
        &mut self.after
    }

    fn instead(&mut self) -> Option<Fact> {
        self.instead.take()
    }
}

/// Notes a change. Returns what the field really has to become, and whether
/// that takes back what this person did before. Nothing if it stays.
pub(super) fn note<T: Change>(all: &mut Vec<T>, mut new: T) -> Option<(T::Value, bool)> {
    let mut mine: Vec<_> = all.extract_if(.., |it| it.is_like(&new)).collect();
    mine.retain_mut(|it| it.after() == new.before());
    let back = mine.iter().position(|it| it.before() == new.after());
    if let Some(instead) = back.and_then(|ix| mine.remove(ix).instead()) {
        *new.after() = instead;
    }
    let to = new.after().clone();
    if to != *new.before() {
        mine.retain(|it| it.before() != new.before() && *it.before() != to);
        for it in &mut mine {
            *it.after() = to.clone();
        }
        mine.push(new);
        let extra = mine.len().saturating_sub(MOST_STEPS);
        all.extend(mine.into_iter().skip(extra));
        let extra = all.len().saturating_sub(MOST);
        all.drain(..extra);
        return Some((to, back.is_some()));
    }
    all.extend(mine);
    None
}
