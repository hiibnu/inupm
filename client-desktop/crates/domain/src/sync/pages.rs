//! What the server puts together for a panel that is open: histories, the
//! messages about a task, and the tasks of a channel. None of it is a record,
//! so it is asked for again when a delivery touches it. See
//! `backend/docs/ARCHITECTURE.md`, sections 40 and 42.

use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use inupm_protocol as wire;
use wire::{
    ConversationId, Delivery, DocId, DocVersion, Happened, Load, MessageId, Page, ProjectId,
    Record, RecordKey, RuleId, RuleRun, TaskChange, TaskId, limits,
};

use super::{
    asks::Need,
    base::{Base, InView},
    convert, convert_tasks, rules,
    view::View,
    write_docs,
};
use crate::{
    ChangeKind, KeyIn, Moment, Paged,
    past::{Past, PastChange, PastStage, PastValue, Sheets},
};

/// The latest changes of a project are not asked for more often.
const LATEST_EVERY: Duration = Duration::from_secs(5);

/// A list from its newest entry on.
#[derive(Clone, Debug)]
struct Sheet<T> {
    items: Vec<T>,
    count: u32,
    is_whole: bool,
}

impl<T: Clone> Sheet<T> {
    /// Puts a new beginning on top of what is here. The rest stays only if
    /// nothing is missing in between.
    fn begin<K: PartialEq>(
        known: Option<Self>,
        page: Vec<T>,
        size: usize,
        count: Option<u32>,
        key: impl Fn(&T) -> K,
    ) -> Self {
        let mut sheet = Self {
            is_whole: page.len() < size,
            count: count.unwrap_or_default(),
            items: page,
        };
        let last = sheet.items.last().map(&key);
        if let Some((known, last)) = known.zip(last)
            && let Some(ix) = known.items.iter().position(|it| key(it) == last)
        {
            sheet.items.extend_from_slice(&known.items[ix + 1..]);
            sheet.is_whole |= known.is_whole;
        }
        sheet
    }

    fn go_on(&mut self, page: Vec<T>, size: usize) {
        self.is_whole = page.len() < size;
        self.items.extend(page);
    }
}

/// A version whose texts are shared with the screen.
#[derive(Clone, Debug)]
struct Older {
    /// Without its texts.
    about: DocVersion,
    title: Arc<str>,
    body: Arc<str>,
}

impl Older {
    fn of(version: &DocVersion) -> Self {
        Self {
            title: version.title.as_str().into(),
            body: version.body.as_str().into(),
            about: DocVersion {
                title: String::new(),
                body: String::new(),
                ..*version
            },
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Pages {
    histories: BTreeMap<TaskId, Sheet<TaskChange>>,
    /// The version of now is among them.
    doc_versions: BTreeMap<DocId, Sheet<Older>>,
    latest: BTreeMap<ProjectId, Vec<TaskChange>>,
    /// When they were asked for last, and whether something came since.
    asked: BTreeMap<ProjectId, (Instant, bool)>,
    talks: BTreeMap<TaskId, Sheet<MessageId>>,
    /// Everything that came along, such as the head of a thread.
    pieces: BTreeMap<TaskId, HashSet<MessageId>>,
    tasks_in: BTreeMap<ConversationId, Vec<TaskId>>,
    runs: BTreeMap<RuleId, Vec<RuleRun>>,
}

impl Pages {
    /// The messages that have to stay for it.
    pub fn messages(&self) -> impl Iterator<Item = MessageId> {
        self.pieces.values().flatten().copied()
    }

    /// Keeps only what is on screen, and nothing about what is out of sight.
    pub fn trim(&mut self, view: &InView, base: &Base) {
        let is_there = |id: &TaskId| base.tasks.contains_key(id);
        let histories = &mut self.histories;
        histories.retain(|id, _| view.histories.contains(id) && is_there(id));
        self.doc_versions
            .retain(|id, _| view.doc_histories.contains(id) && base.docs.contains_key(id));
        let is_shown =
            |id: &ProjectId| view.overviews.contains(id) && base.projects.contains_key(id);
        self.latest.retain(|id, _| is_shown(id));
        for changes in self.latest.values_mut() {
            changes.retain(|it| is_there(&it.task));
        }
        self.asked.retain(|id, _| is_shown(id));
        self.talks
            .retain(|id, _| view.tasks.contains(id) && is_there(id));
        self.pieces
            .retain(|id, _| view.tasks.contains(id) && is_there(id));
        self.tasks_in
            .retain(|id, _| view.tasks_in.contains(id) && base.chats.contains_key(id));
        self.runs
            .retain(|id, _| view.rules.contains(id) && base.rules.contains_key(id));
    }

    /// Where the history of a task goes on.
    pub fn history_end(&self, task: TaskId) -> Option<u32> {
        let sheet = self.histories.get(&task).filter(|it| !it.is_whole)?;
        Some(sheet.items.last()?.number)
    }

    /// Where the versions of a document go on.
    pub fn versions_end(&self, doc: DocId) -> Option<u32> {
        let sheet = self.doc_versions.get(&doc).filter(|it| !it.is_whole)?;
        Some(sheet.items.last()?.about.number)
    }

    pub fn talk_end(&self, task: TaskId) -> Option<MessageId> {
        let sheet = self.talks.get(&task).filter(|it| !it.is_whole)?;
        sheet.items.last().copied()
    }

    /// Takes in the answer to one of these questions.
    pub fn take(&mut self, need: &Need, page: &Page) {
        match need {
            Need::History(task, before) => {
                let changes = page.changes.iter().filter(|it| it.task == *task);
                let changes: Vec<_> = changes.cloned().collect();
                let size = limits::HISTORY_PAGE;
                if before.is_none() {
                    let known = self.histories.remove(task);
                    let sheet = Sheet::begin(known, changes, size, page.count, |it| it.number);
                    self.histories.insert(*task, sheet);
                } else if self.history_end(*task) == *before
                    && let Some(sheet) = self.histories.get_mut(task)
                {
                    sheet.go_on(changes, size);
                }
            }
            Need::DocVersions(doc, before) => {
                let versions: Vec<_> = page.versions.iter().map(Older::of).collect();
                // A page can end early because the texts are long.
                let size = if page.has_older { 0 } else { usize::MAX };
                if before.is_none() {
                    let known = self.doc_versions.remove(doc);
                    let sheet = Sheet::begin(known, versions, size, None, |it| it.about.number);
                    self.doc_versions.insert(*doc, sheet);
                } else if self.versions_end(*doc) == *before
                    && let Some(sheet) = self.doc_versions.get_mut(doc)
                {
                    sheet.go_on(versions, size);
                }
            }
            Need::LatestChanges(project) => {
                self.latest.insert(*project, page.changes.clone());
            }
            Need::Talk(task, before) => {
                let size = limits::TALK_PAGE;
                let messages = page.messages.clone();
                let came = page.records.iter().filter_map(|record| match record {
                    Record::Message(message) => Some(message.id),
                    _ => None,
                });
                if before.is_none() {
                    let known = self.talks.remove(task);
                    let sheet = Sheet::begin(known, messages, size, page.count, |it| *it);
                    self.talks.insert(*task, sheet);
                } else if self.talk_end(*task) == *before
                    && let Some(sheet) = self.talks.get_mut(task)
                {
                    sheet.go_on(messages, size);
                } else {
                    return;
                }
                self.pieces.entry(*task).or_default().extend(came);
            }
            Need::TasksIn(conversation) => {
                self.tasks_in.insert(*conversation, page.tasks.clone());
            }
            Need::RuleRuns(rule) => _ = self.runs.insert(*rule, page.runs.clone()),
            _ => {}
        }
    }

    /// What a delivery makes old. Ask before the copy takes it in.
    pub fn touched(&mut self, news: &Delivery, view: &InView, base: &Base) -> Vec<Need> {
        // The version of now can go on under the same number.
        for doc in news.records.iter().filter_map(|record| match record {
            Record::Doc(doc) => Some(doc),
            _ => None,
        }) {
            let sheet = self.doc_versions.get_mut(&doc.id);
            let mut known = sheet.into_iter().flat_map(|it| &mut it.items);
            if let Some(known) = known.find(|it| it.about.number == doc.now.number) {
                *known = Older::of(&doc.now);
            }
        }
        let is_all = !news.lost.is_empty() || !news.gained.is_empty();
        let tasks = news.records.iter().filter_map(|record| match record {
            Record::Task(task) => Some(task),
            _ => None,
        });
        let messages = || {
            news.records.iter().filter_map(|record| match record {
                Record::Message(message) => Some(message),
                _ => None,
            })
        };
        let removed = || {
            news.removed.iter().filter_map(|key| match key {
                RecordKey::Message { id } => Some(*id),
                _ => None,
            })
        };
        let mut needs = Vec::new();
        let changed: HashSet<TaskId> = tasks.clone().map(|it| it.id).collect();
        let histories = view.histories.iter();
        let histories = histories.filter(|id| is_all || changed.contains(id));
        needs.extend(histories.map(|id| Need::History(*id, None)));
        let has_new_version = |id: &DocId| {
            let known = base.docs.get(id).map(|it| it.now.number);
            let mut records = news.records.iter();
            records.any(|it| match it {
                Record::Doc(it) => it.id == *id && Some(it.now.number) != known,
                _ => false,
            })
        };
        let docs = view.doc_histories.iter();
        let docs = docs.filter(|id| is_all || has_new_version(id));
        needs.extend(docs.map(|id| Need::DocVersions(*id, None)));
        let mut projects: HashSet<_> = tasks.map(|it| it.project).collect();
        projects.extend(news.removed.iter().filter_map(|key| match key {
            RecordKey::Task { id } => Some(base.tasks.get(id)?.project),
            _ => None,
        }));
        for (id, (_, is_old)) in &mut self.asked {
            *is_old |= is_all || projects.contains(id);
        }
        for task in &view.tasks {
            let known = self.talks.get(task);
            let is_known = |id: &MessageId| known.is_some_and(|it| it.items.contains(id));
            let is_about = |it: &wire::Message| {
                it.task.as_ref().is_some_and(|it| it.task == *task) || is_known(&it.id)
            };
            if is_all || messages().any(is_about) || removed().any(|id| is_known(&id)) {
                needs.push(Need::Talk(*task, None));
            }
        }
        for chat in &view.tasks_in {
            let last = base.chats.get(chat);
            let last = last.and_then(|it| it.messages.last_key_value());
            let last = last.map(|(position, _)| *position);
            // An old message can have lost its task without being here.
            let may_count = |it: &wire::Message| {
                it.conversation == *chat && (it.task.is_some() || Some(it.position) <= last)
            };
            let had_task = |id: MessageId| {
                let message = base.message(id);
                message.is_none_or(|it| it.conversation == *chat && it.task.is_some())
            };
            if is_all || messages().any(may_count) || removed().any(had_task) {
                needs.push(Need::TasksIn(*chat));
            }
        }
        let has_run = |id: &RuleId| {
            let known = base.rules.get(id).map(|it| it.last_run);
            let mut records = news.records.iter();
            records.any(|it| match it {
                Record::Rule(it) => it.id == *id && Some(it.last_run) != known,
                _ => false,
            })
        };
        let rules = view.rules.iter().filter(|id| is_all || has_run(id));
        needs.extend(rules.map(|id| Need::RuleRuns(*id)));
        needs
    }

    /// The overviews that want to be asked for by now.
    pub fn due(&mut self, view: &InView) -> Vec<Need> {
        let now = Instant::now();
        let mut due = Vec::new();
        for project in &view.overviews {
            let is_due = self.asked.get(project).is_none_or(|(at, is_old)| {
                *is_old && now.saturating_duration_since(*at) >= LATEST_EVERY
            });
            if is_due {
                self.asked.insert(*project, (now, false));
                due.push(Need::LatestChanges(*project));
            }
        }
        due
    }

    /// How long until [`Self::due`] has something to say.
    pub fn next_due(&self) -> Option<Duration> {
        let old = self.asked.values().filter(|(_, is_old)| *is_old);
        old.map(|(at, _)| LATEST_EVERY.saturating_sub(at.elapsed()))
            .min()
    }

    // shortcut: written anew at every step, which is fine for the one or two
    // panels that are open. Keep what did not change if histories get long.
    pub fn show(&self, view: &View, utc_offset: i64, is_loading: impl Fn(&Need) -> bool) -> Sheets {
        let past = |it: &TaskChange| past(it, view, utc_offset);
        let count = |it: u32| usize::try_from(it).unwrap_or(usize::MAX);
        let histories = self.histories.iter().map(|(id, sheet)| {
            let items: Vec<_> = sheet.items.iter().filter_map(past).collect();
            let paged = Paged {
                count: count(sheet.count).max(sheet.items.len()),
                items,
                is_whole: sheet.is_whole,
                is_loading: is_loading(&Need::History(*id, self.history_end(*id))),
            };
            ((*id).into(), paged)
        });
        let about = self.talks.iter().map(|(id, sheet)| {
            let paged = Paged {
                items: sheet.items.iter().map(|it| (*it).into()).collect(),
                count: count(sheet.count).max(sheet.items.len()),
                is_whole: sheet.is_whole,
                is_loading: is_loading(&Need::Talk(*id, self.talk_end(*id))),
            };
            ((*id).into(), paged)
        });
        let doc_versions = self.doc_versions.iter().filter_map(|(id, sheet)| {
            let now = view.docs.get(id)?.doc.now.number;
            let older = sheet.items.iter().filter(|it| it.about.number < now);
            let older = older.map(|it| {
                let (title, body) = (Arc::clone(&it.title), Arc::clone(&it.body));
                write_docs::version(&it.about, title, body, utc_offset)
            });
            let items: Vec<_> = older.collect();
            let paged = Paged {
                count: items.len(),
                items,
                is_whole: sheet.is_whole,
                is_loading: is_loading(&Need::DocVersions(*id, self.versions_end(*id))),
            };
            Some(((*id).into(), paged))
        });
        let latest = self.latest.iter().map(|(id, changes)| {
            let changes = changes.iter().filter_map(past);
            ((*id).into(), changes.collect())
        });
        let tasks_in = self.tasks_in.iter().map(|(id, tasks)| {
            let tasks = tasks.iter().map(|it| (*it).into());
            ((*id).into(), tasks.collect())
        });
        let runs = self.runs.iter().map(|(id, runs)| {
            let runs = runs.iter().filter_map(|it| rules::run(it, utc_offset));
            ((*id).into(), runs.collect())
        });
        Sheets {
            histories: histories.collect(),
            doc_versions: doc_versions.collect(),
            latest: latest.collect(),
            talks: about.collect(),
            tasks_in: tasks_in.collect(),
            runs: runs.collect(),
            is_online: false,
        }
    }
}

/// How to say one of these questions.
pub(super) fn load(need: &Need, base: &Base) -> Option<Load> {
    let is_there = |id: &TaskId| base.tasks.contains_key(id);
    Some(match need {
        Need::Comments(task, before) => is_there(task).then_some(Load::Comments {
            task: *task,
            before: *before,
        })?,
        Need::CommentPieces(comments) | Need::InboxPieces(comments) => Load::CommentPieces {
            comments: comments.clone(),
        },
        Need::History(task, before) => is_there(task).then_some(Load::History {
            task: *task,
            before: *before,
        })?,
        Need::Talk(task, before) => is_there(task).then_some(Load::Talk {
            task: *task,
            before: *before,
        })?,
        Need::DocVersions(doc, before) => {
            let is_there = base.docs.contains_key(doc);
            is_there.then_some(Load::DocVersions {
                doc: *doc,
                before: *before,
            })?
        }
        Need::LatestChanges(project) => Load::LatestChanges { project: *project },
        Need::Inbox(filter, before) => Load::Inbox {
            filter: *filter,
            before: *before,
        },
        Need::TasksIn(conversation) => Load::TasksIn {
            conversation: *conversation,
        },
        Need::RuleRuns(rule) => {
            let is_there = base.rules.contains_key(rule);
            is_there.then_some(Load::RuleRuns { rule: *rule })?
        }
        _ => return None,
    })
}

/// Nothing for an entry about a task that is out of sight by now.
fn past(of: &TaskChange, view: &View, utc_offset: i64) -> Option<PastChange> {
    let key = |it: &wire::KeyIn| {
        let project = view.projects.get(&it.project.into())?;
        Some(format!("{}-{}", project.prefix, it.number).into())
    };
    let any_key = |it: &Option<wire::KeyIn>| it.as_ref().and_then(key);
    let in_project = |it: &Option<wire::KeyIn>| {
        let it = it.as_ref()?;
        Some(KeyIn {
            project: it.project.into(),
            key: key(it)?,
        })
    };
    let stage = |it: &wire::StageMark| PastStage {
        kind: convert::status(it.kind),
        name: it.name.as_deref().map(Into::into),
    };
    let value = |it: &wire::SaidIn| match &it.option {
        Some(option) => Some(PastValue::Option(option.as_str().into())),
        None => convert_tasks::value(&it.value).map(PastValue::Value),
    };
    let relation = |it: Option<wire::RelationKind>| it.and_then(convert_tasks::relation);
    let what = match &of.what {
        Happened::Copied { of } => Past::Copied(any_key(of)),
        Happened::Repeated { after } => Past::Repeated(any_key(after)),
        Happened::Stage { from, to } => Past::Stage {
            from: stage(from),
            to: stage(to),
        },
        Happened::Tagged { name, .. } => Past::Tagged(name.as_str().into()),
        Happened::Untagged { name, .. } => Past::Untagged(name.as_str().into()),
        Happened::PartAdded { part } => Past::Part {
            is_new: true,
            key: any_key(part),
        },
        Happened::PartRemoved { part } => Past::Part {
            is_new: false,
            key: any_key(part),
        },
        Happened::Whole {
            was_part,
            is_part,
            from,
            to,
        } => Past::Whole {
            was_part: *was_part,
            is_part: *is_part,
            from: any_key(from),
            to: any_key(to),
        },
        Happened::Project { from, to } => Past::Project {
            from: in_project(from),
            to: in_project(to),
        },
        Happened::Value { name, from, to, .. } => Past::Field {
            name: name.as_str().into(),
            from: from.as_ref().and_then(value),
            to: to.as_ref().and_then(value),
        },
        Happened::Repeat { to, .. } => {
            let known = to.and_then(convert_tasks::repeat);
            Past::repeats(known, known.is_some() == to.is_some())
        }
        Happened::Relation { other, from, to } => Past::Plain(ChangeKind::Relation {
            other: key(other)?,
            from: relation(*from),
            to: relation(*to),
        }),
        other => plain(other).map_or(Past::Unknown, Past::Plain),
    };
    Some(PastChange {
        task: of.task.into(),
        number: of.number,
        by: convert::actor(of.by, of.rule.as_ref()),
        at: Moment::of(of.at, utc_offset),
        what,
    })
}

/// What needs no name that can be another one by now.
fn plain(of: &Happened) -> Option<ChangeKind> {
    let text = |it: &String| it.as_str().into();
    Some(match of {
        Happened::Created => ChangeKind::Created,
        Happened::FromTemplate { name } => ChangeKind::FromTemplate(text(name)),
        Happened::Title { from, to } => ChangeKind::Title {
            from: text(from),
            to: text(to),
        },
        // The words are not told.
        Happened::Description { .. } => ChangeKind::Description {
            from: "".into(),
            to: "".into(),
        },
        Happened::Priority { from, to } => ChangeKind::Priority {
            from: convert::priority(*from),
            to: convert::priority(*to),
        },
        Happened::Owner { from, to } => ChangeKind::Owner {
            from: (*from).into(),
            to: (*to).into(),
        },
        Happened::Dates { from, to } => ChangeKind::Dates {
            from: convert::dates(*from),
            to: convert::dates(*to),
        },
        Happened::Helpers { from, to } => ChangeKind::Helpers {
            from: convert::people(from),
            to: convert::people(to),
        },
        Happened::StepAdded { step, text: it } => ChangeKind::StepAdded {
            id: (*step).into(),
            text: text(it),
        },
        Happened::StepRenamed { step, from, to } => ChangeKind::StepRenamed {
            id: (*step).into(),
            from: text(from),
            to: text(to),
        },
        Happened::StepDone { step, text: it } => ChangeKind::StepDone {
            id: (*step).into(),
            text: text(it),
        },
        Happened::StepReopened { step, text: it } => ChangeKind::StepReopened {
            id: (*step).into(),
            text: text(it),
        },
        Happened::StepRemoved { step, text: it } => ChangeKind::StepRemoved {
            id: (*step).into(),
            text: text(it),
        },
        Happened::StepOwner {
            step,
            text: it,
            from,
            to,
        } => ChangeKind::StepOwner {
            id: (*step).into(),
            text: text(it),
            from: from.map(Into::into),
            to: to.map(Into::into),
        },
        Happened::StepDue {
            step,
            text: it,
            from,
            to,
        } => ChangeKind::StepDue {
            id: (*step).into(),
            text: text(it),
            from: convert_tasks::due(*from),
            to: convert_tasks::due(*to),
        },
        _ => return None,
    })
}
