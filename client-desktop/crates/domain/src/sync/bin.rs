//! What this person deleted, to show it again at once if they take that back.
//! The server puts back what it has, not what is in here.

use inupm_protocol as wire;
use wire::{MessageId, Record, RecordKey, Scope, TaskId};

/// A notice offers to take back only the last deletions.
const MOST: usize = 300;

#[derive(Clone, Debug, Default)]
pub(super) struct Bin {
    /// The oldest first. The content goes when its scope goes out of sight, but
    /// that it was deleted here is still worth knowing: whatever returns with
    /// the same ID is no new thing.
    items: Vec<(RecordKey, Option<Record>)>,
}

impl Bin {
    pub fn put(&mut self, record: Record) {
        let key = record.key();
        self.items.retain(|(other, _)| *other != key);
        self.items.push((key, Some(record)));
        let extra = self.items.len().saturating_sub(MOST);
        self.items.drain(..extra);
    }

    pub fn holds(&self, key: RecordKey) -> bool {
        self.items.iter().any(|(other, _)| *other == key)
    }

    fn get(&self, key: RecordKey) -> Option<&Record> {
        let (_, record) = self.items.iter().find(|(other, _)| *other == key)?;
        record.as_ref()
    }

    pub fn message(&self, id: MessageId) -> Option<&wire::Message> {
        match self.get(RecordKey::Message { id })? {
            Record::Message(message) => Some(message),
            _ => None,
        }
    }

    pub fn task(&self, id: TaskId) -> Option<&wire::Task> {
        match self.get(RecordKey::Task { id })? {
            Record::Task(task) => Some(task),
            _ => None,
        }
    }

    /// Forgets the content of everything that is no longer in sight.
    pub fn keep_only(&mut self, is_in_sight: impl Fn(Scope) -> bool) {
        for (_, record) in &mut self.items {
            record.take_if(|record| !is_in_sight(record.scope()));
        }
    }

    pub fn keys(&self) -> Vec<RecordKey> {
        self.items.iter().map(|(key, _)| *key).collect()
    }

    pub fn records(&self) -> Vec<Record> {
        let records = self.items.iter();
        records.filter_map(|(_, record)| record.clone()).collect()
    }

    pub fn from_parts(keys: Vec<RecordKey>, records: Vec<Record>) -> Self {
        let mut items: Vec<_> = keys.into_iter().map(|key| (key, None)).collect();
        for record in records {
            let key = record.key();
            if let Some(item) = items.iter_mut().find(|(other, _)| *other == key) {
                item.1 = Some(record);
            }
        }
        Self { items }
    }
}
