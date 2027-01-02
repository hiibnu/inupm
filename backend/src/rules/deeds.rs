//! What a rule does, through the same functions as the commands of a person.

use std::collections::{BTreeMap, BTreeSet};

use inupm_domain::{RuleWord, has_rule_word};
use inupm_protocol::{
    ApprovalKind, Command, ConversationId, Dates, LinkIs, MemberId, NewApproval, NewDetails,
    NewMessage, NewTask, Priority, ProjectId, RefusalReason, RuleDeed, RuleHome, RunFailure,
    RunStep, RunSubject, Scope, StageId, TagId, TaskField, TaskId, limits,
};

use super::{
    plans::stage_meanings,
    words::{About, TaskNow, cut},
};
use crate::{
    Result, chat,
    inbox::Words,
    projects::meanings,
    tasks::{Workplace, may_work},
    workspaces::{Change, Step, Stop, visible},
};

/// Texts for each person that a run tells something.
pub type Told = BTreeMap<MemberId, String>;

/// Why a deed was left out. Only an error takes back what the others did.
enum Left {
    Out(RunFailure),
    Failed(crate::Error),
}

impl<E: Into<crate::Error>> From<E> for Left {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

type Done<T = RunStep> = Result<T, Left>;

/// What a refusal means, where `closed` is out of reach.
fn done<T>(step: Step<T>, closed: RunFailure) -> Done<T> {
    step.map_err(|stop| match stop {
        Stop::Refused(RefusalReason::Unavailable) => Left::Out(closed),
        Stop::Refused(_) | Stop::TooMany(_) => Left::Out(RunFailure::Other),
        Stop::Failed(error) => Left::Failed(error),
    })
}

fn or(is_so: bool, why: RunFailure) -> Done<()> {
    is_so.then_some(()).ok_or(Left::Out(why))
}

/// Does one deed after the other, each as a whole or not at all.
pub async fn act(
    change: &mut Change<'_>,
    home: RuleHome,
    deeds: &[RuleDeed],
    about: &About,
) -> Result<(Vec<RunStep>, Told)> {
    let mut run = Run {
        home,
        about,
        task: about.task(),
        told: Told::new(),
    };
    let mut steps = Vec::with_capacity(deeds.len());
    for deed in deeds {
        let before = change.before().await?;
        let done = run.act(change, deed).await;
        change.after(before, done.is_ok()).await?;
        steps.push(match done {
            Ok(step) => step,
            Err(Left::Out(why)) => RunStep::Failed { why },
            Err(Left::Failed(error)) => return Err(error),
        });
    }
    Ok((steps, run.told))
}

struct Run<'a> {
    home: RuleHome,
    about: &'a About,
    /// The one that the next deed is about.
    task: Option<i64>,
    told: Told,
}

impl Run<'_> {
    async fn act(&mut self, change: &mut Change<'_>, deed: &RuleDeed) -> Done {
        // As it is now: an earlier deed may have changed it.
        let task = match self.task {
            Some(id) => TaskNow::find(change, id).await?,
            None => None,
        };
        let task = task.as_ref();
        match deed {
            RuleDeed::Post { conversation, text } => {
                let body = cut(&self.about.fill(text, task), limits::MESSAGE);
                let [names, typed] = self.about.fill_calls(text, task);
                let calls = Words {
                    typed: &typed,
                    ..Words::new(&names)
                };
                post(change, *conversation, body, calls).await
            }
            RuleDeed::MakeTask {
                project,
                title,
                owner,
            } => {
                let title = limits::clean_title(&self.about.fill(title, task));
                let title = cut(&title, limits::TASK_TITLE);
                self.make_task(change, *project, title, *owner).await
            }
            RuleDeed::Assign { member } => assign(change, task, *member).await,
            RuleDeed::SetStage { stage } => set_stage(change, task, *stage).await,
            RuleDeed::AddTag { tag } => add_tag(change, task, *tag).await,
            RuleDeed::Ask { member, title } => {
                self.may_hear(change, *member, title, task).await?;
                let title = limits::clean_title(&self.about.fill(title, task));
                self.ask(change, *member, cut(&title, limits::APPROVAL_TITLE))
                    .await
            }
            RuleDeed::Tell { member, text } => {
                self.may_hear(change, *member, text, task).await?;
                let text = cut(&self.about.fill(text, task), limits::RULE_TEXT);
                self.tell(change, *member, text).await
            }
            RuleDeed::Unknown => Err(Left::Out(RunFailure::Other)),
        }
    }

    /// A text stays with whoever gets it, so they have to see the task and the
    /// project that it names.
    async fn may_hear(
        &self,
        change: &mut Change<'_>,
        member: MemberId,
        text: &str,
        task: Option<&TaskNow>,
    ) -> Done<()> {
        let mut scopes = BTreeSet::new();
        if let Some(task) = task
            && has_rule_word(text, &[RuleWord::Task, RuleWord::Owner])
        {
            scopes.insert(task.scope()?);
        }
        if let RuleHome::Project { project } = self.home
            && has_rule_word(text, &[RuleWord::Place])
        {
            scopes.insert(Scope::Project { id: project });
        }
        let visible = visible(change.conn, change.workspace, &[member], Some(&scopes)).await?;
        let sees_all = scopes.into_iter().all(|it| visible.sees(member, it));
        or(sees_all, RunFailure::NoPerson)
    }

    /// From the message that set the rule off, if it is about no other task
    /// yet, and with a line about it in the channel of the rule.
    async fn make_task(
        &mut self,
        change: &mut Change<'_>,
        project: ProjectId,
        title: String,
        owner: MemberId,
    ) -> Done {
        let found = Workplace::find(change, project).await;
        let place = done(found, RunFailure::NoProject)?;
        // Whatever is private belongs to whoever sees it.
        let owner = match place.keeper {
            Some(keeper) => keeper.try_into()?,
            None => owner,
        };
        let can_own = may_work(change, &place, owner).await?;
        or(can_own, RunFailure::NoPerson)?;
        let first = "
            SELECT id FROM stages WHERE workspace_id = $1 AND project_id = $2
                AND deleted_at IS NULL
            ORDER BY place LIMIT 1
        ";
        let query = sqlx::query_scalar::<_, i64>(first).bind(change.workspace_id());
        let query = query.bind(i64::from(project));
        let stage = query.fetch_one(&mut *change.conn).await?.try_into()?;
        let task = TaskId::from(change.tools.mint.next(change.now)?);
        let new = NewTask {
            id: task,
            project,
            title: title.clone(),
            description: String::new(),
            stage,
            priority: Priority::Normal,
            owner,
            dates: Dates::default(),
            after: None,
            details: NewDetails::default(),
        };
        let made = change.run_within(&Command::CreateTask(new)).await;
        done(made, RunFailure::NoProject)?;
        if place.keeper.is_none() {
            self.show(change, task).await?;
        }
        self.task = Some(task.into());
        Ok(RunStep::Made {
            project,
            title,
            owner,
            task,
        })
    }

    /// The task is there whether this works or not: whoever the rule runs as
    /// may not post in the channel, and the message may show another task.
    async fn show(&self, change: &mut Change<'_>, task: TaskId) -> Result<()> {
        if let RunSubject::Message { message, .. } = self.about.subject {
            let link = Command::LinkMessage {
                message,
                task: Some(task),
                only_if: Some(LinkIs { task: None }),
            };
            let before = change.before().await?;
            let linked = change.run_within(&link).await;
            change.after(before, linked.is_ok()).await?;
            unless_failed(linked)?;
        }
        if let RuleHome::Channel { conversation } = self.home {
            let id = chat::free_id(change).await?;
            let line = NewMessage {
                shares: Some(task),
                ..NewMessage::text(id, conversation, String::new())
            };
            let before = change.before().await?;
            let shown = chat::post_for_rule(change, &line, Words::new("")).await;
            change.after(before, shown.is_ok()).await?;
            unless_failed(shown)?;
        }
        Ok(())
    }

    /// The request is about the task that set the rule off, if the one who is
    /// asked sees it.
    async fn ask(&self, change: &mut Change<'_>, member: MemberId, title: String) -> Done {
        works_here(change, member).await?;
        let task = match self.about.task() {
            Some(task) => TaskNow::find(change, task).await?,
            None => None,
        };
        let task = match task {
            Some(task) => {
                let id = task.project_id.try_into()?;
                let scope = Scope::Project { id };
                let (scopes, who) = ([scope].into(), [member]);
                let seen = visible(change.conn, change.workspace, &who, Some(&scopes));
                seen.await?.sees(member, scope).then_some(task.id)
            }
            None => None,
        };
        let approval = change.tools.mint.next(change.now)?.into();
        let new = NewApproval {
            id: approval,
            what: ApprovalKind::Other,
            title: title.clone(),
            note: String::new(),
            files: Vec::new(),
            approvers: vec![member],
            is_in_order: false,
            task: task.map(TryInto::try_into).transpose()?,
            card: None,
        };
        let asked = change.run_within(&Command::AskApproval(new)).await;
        done(asked, RunFailure::Other)?;
        Ok(RunStep::Asked {
            member,
            title,
            approval,
        })
    }

    async fn tell(&mut self, change: &mut Change<'_>, member: MemberId, text: String) -> Done {
        works_here(change, member).await?;
        or(!text.is_empty(), RunFailure::Other)?;
        done(change.may_tell(), RunFailure::Other)?;
        let told = self.told.entry(member).or_default();
        if !told.is_empty() {
            told.push('\n');
        }
        told.push_str(&text);
        Ok(RunStep::Told { member, text })
    }
}

/// A refusal is as good as having done it.
fn unless_failed(step: Step) -> Result<()> {
    match step {
        Err(Stop::Failed(error)) => Err(error),
        _ => Ok(()),
    }
}

async fn works_here(change: &mut Change<'_>, member: MemberId) -> Done<()> {
    or(
        chat::are_active(change, &[member]).await?,
        RunFailure::NoPerson,
    )
}

async fn post(
    change: &mut Change<'_>,
    conversation: ConversationId,
    body: String,
    calls: Words<'_>,
) -> Done {
    let message = NewMessage::text(chat::free_id(change).await?, conversation, body);
    let posted = chat::post_for_rule(change, &message, calls).await;
    done(posted, RunFailure::ClosedChat)?;
    Ok(RunStep::Posted {
        conversation,
        text: message.body,
        message: message.id,
    })
}

async fn assign(change: &mut Change<'_>, task: Option<&TaskNow>, to: MemberId) -> Done {
    let now = task.ok_or(Left::Out(RunFailure::NoTask))?;
    works_here(change, to).await?;
    or(now.owner_id != i64::from(to), RunFailure::AlreadySo)?;
    let task = now.id.try_into()?;
    let give = Command::ChangeTask {
        task,
        to: TaskField::Owner { value: to },
        only_if: None,
    };
    // What is private has one owner for ever.
    done(change.run_within(&give).await, RunFailure::NoPerson)?;
    Ok(RunStep::Assigned { task, to })
}

async fn set_stage(change: &mut Change<'_>, task: Option<&TaskNow>, stage: StageId) -> Done {
    let now = task.ok_or(Left::Out(RunFailure::NoTask))?;
    let stage = i64::from(stage);
    let means = stage_meanings(change, &[stage]).await?;
    let to = *means.get(&stage).ok_or(Left::Out(RunFailure::NoStage))?;
    or(now.stage_id != to, RunFailure::AlreadySo)?;
    let (task, to) = (now.id.try_into()?, to.try_into()?);
    let set = Command::ChangeTask {
        task,
        to: TaskField::Stage { value: to },
        only_if: None,
    };
    // Also one of another project, which is refused.
    done(change.run_within(&set).await, RunFailure::NoStage)?;
    Ok(RunStep::Moved { task, to })
}

async fn add_tag(change: &mut Change<'_>, task: Option<&TaskNow>, tag: TagId) -> Done {
    let now = task.ok_or(Left::Out(RunFailure::NoTask))?;
    let tag = i64::from(tag);
    let means = meanings(change, &[tag]).await?;
    let means = means.get(&tag).ok_or(Left::Out(RunFailure::NoTag))?;
    or(
        !now.tags(change).await?.contains(&means.id),
        RunFailure::AlreadySo,
    )?;
    let (task, tag) = (now.id.try_into()?, means.tag()?);
    let add = Command::TagTask {
        task,
        tag,
        is_on: true,
        before: None,
    };
    done(change.run_within(&add).await, RunFailure::NoTag)?;
    Ok(RunStep::Tagged { task, tag })
}
