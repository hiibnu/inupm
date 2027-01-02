//! What a rule is about at this moment, for its conditions and for the words
//! that stand for something else in its texts.

use inupm_domain::{RuleWord, fill_in};
use inupm_protocol::{MemberId, Priority, RuleCondition, RuleHome, RunSubject, Scope, limits};
use sqlx::FromRow;

use super::columns;
use crate::{
    Result,
    projects::meanings,
    workspaces::{Change, word},
};

/// The task that a deed is about, if it is there and in sight.
#[derive(FromRow)]
pub struct TaskNow {
    pub id: i64,
    pub project_id: i64,
    pub stage_id: i64,
    pub owner_id: i64,
    priority: String,
    named: String,
    owner: String,
}

impl TaskNow {
    pub async fn find(change: &mut Change<'_>, id: i64) -> Result<Option<Self>> {
        let find = "
            SELECT t.id, t.project_id, t.stage_id, t.owner_id, t.priority,
                p.prefix || '-' || t.number || ' ' || t.title AS named, m.name AS owner
            FROM tasks t
                JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
                JOIN members m ON m.workspace_id = t.workspace_id AND m.id = t.owner_id
            WHERE t.workspace_id = $1 AND t.id = $2 AND t.deleted_at IS NULL
                AND NOT p.is_archived AND (p.keeper_id IS NULL OR p.keeper_id = $3)
        ";
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let query = query.bind(id).bind(i64::from(change.me));
        let found: Option<Self> = query.fetch_optional(&mut *change.conn).await?;
        let Some(task) = found else {
            return Ok(None);
        };
        let is_seen = change.sees(task.scope()?).await?;
        Ok(is_seen.then_some(task))
    }

    pub fn scope(&self) -> Result<Scope> {
        let id = self.project_id.try_into()?;
        Ok(Scope::Project { id })
    }

    /// What its tags mean now.
    pub async fn tags(&self, change: &mut Change<'_>) -> Result<Vec<i64>> {
        let tags = "SELECT tag_id FROM task_tags WHERE workspace_id = $1 AND task_id = $2";
        let query = sqlx::query_scalar(tags).bind(change.workspace_id());
        let tags: Vec<i64> = query.bind(self.id).fetch_all(&mut *change.conn).await?;
        let means = meanings(change, &tags).await?;
        Ok(means.values().map(|it| it.id).collect())
    }
}

/// Who a run is about: whoever came, or who said the message.
#[derive(FromRow)]
struct Person {
    id: i64,
    name: String,
    /// A rule said it.
    is_rule: bool,
}

/// What set a rule off, as it is now.
pub struct About {
    pub subject: RunSubject,
    message: Option<String>,
    person: Option<Person>,
    /// What the home is called.
    place: String,
}

impl About {
    /// Nothing if it is gone, or is not in the home of the rule any more.
    pub async fn find(
        change: &mut Change<'_>,
        home: RuleHome,
        subject: RunSubject,
    ) -> Result<Option<Self>> {
        let (conversation, project) = columns(home);
        let conversation = conversation.map(i64::from);
        let mut about = Self {
            subject,
            message: None,
            person: None,
            place: place(change, home).await?,
        };
        match subject {
            RunSubject::Task { task } => {
                let task = TaskNow::find(change, task.into()).await?;
                let is_here =
                    |it: &TaskNow| project.is_some_and(|id| it.project_id == i64::from(id));
                if !task.is_some_and(|it| is_here(&it)) {
                    return Ok(None);
                }
            }
            RunSubject::Message { message, .. } => {
                let find = "
                    SELECT s.body, s.author_id AS id, coalesce(r.name, m.name) AS name,
                        s.rule_id IS NOT NULL AS is_rule
                    FROM messages s
                        JOIN members m ON m.workspace_id = s.workspace_id AND m.id = s.author_id
                        LEFT JOIN rules r ON r.workspace_id = s.workspace_id AND r.id = s.rule_id
                    WHERE s.workspace_id = $1 AND s.id = $2 AND s.conversation_id = $3
                        AND s.deleted_at IS NULL AND s.body IS NOT NULL
                ";
                let query = sqlx::query_as::<_, Said>(find).bind(change.workspace_id());
                let query = query.bind(i64::from(message)).bind(conversation);
                let Some(said) = query.fetch_optional(&mut *change.conn).await? else {
                    return Ok(None);
                };
                about.message = Some(limits::clean_title(&said.body));
                about.person = Some(said.person);
            }
            RunSubject::Person { member, .. } => {
                let find = "
                    SELECT m.id, m.name, false AS is_rule FROM conversation_members i
                        JOIN members m ON m.workspace_id = i.workspace_id AND m.id = i.member_id
                    WHERE i.workspace_id = $1 AND i.conversation_id = $2 AND i.member_id = $3
                        AND m.is_active
                ";
                let query = sqlx::query_as(find).bind(change.workspace_id());
                let query = query.bind(conversation).bind(i64::from(member));
                about.person = query.fetch_optional(&mut *change.conn).await?;
                if about.person.is_none() {
                    return Ok(None);
                }
            }
            RunSubject::Clock { .. } => {}
            RunSubject::Unknown => return Ok(None),
        }
        Ok(Some(about))
    }

    /// The task that set the rule off.
    pub fn task(&self) -> Option<i64> {
        match self.subject {
            RunSubject::Task { task } => Some(task.into()),
            _ => None,
        }
    }

    pub async fn holds(
        &self,
        change: &mut Change<'_>,
        conditions: &[RuleCondition],
    ) -> Result<bool> {
        let task = match self.task() {
            Some(id) if !conditions.is_empty() => TaskNow::find(change, id).await?,
            _ => None,
        };
        for condition in conditions {
            let holds = match (condition, &task) {
                (RuleCondition::Owner { member }, Some(task)) => {
                    task.owner_id == i64::from(*member)
                }
                (RuleCondition::Priority { priority }, Some(task)) => {
                    word::<Priority>(&task.priority)? == *priority
                }
                (RuleCondition::Tag { tag }, Some(task)) => {
                    let tag = i64::from(*tag);
                    let means = meanings(change, &[tag]).await?;
                    match means.get(&tag) {
                        Some(means) => task.tags(change).await?.contains(&means.id),
                        None => false,
                    }
                }
                (RuleCondition::Author { member }, _) => self.is_said_by(*member),
                _ => false,
            };
            if !holds {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Nobody wrote what a rule said.
    fn is_said_by(&self, member: MemberId) -> bool {
        let author = self.person.as_ref().filter(|_| self.message.is_some());
        author.is_some_and(|it| !it.is_rule && it.id == i64::from(member))
    }

    /// A text with everything that is known written into it.
    pub fn fill(&self, text: &str, task: Option<&TaskNow>) -> String {
        fill_in(text, |word| match word {
            RuleWord::Task => task.map(|it| it.named.clone()),
            RuleWord::Owner => task.map(|it| first_name(&it.owner)),
            RuleWord::Message => self.message.clone(),
            RuleWord::Person => self.person.as_ref().map(|it| {
                if it.is_rule {
                    it.name.clone()
                } else {
                    first_name(&it.name)
                }
            }),
            RuleWord::Place => Some(self.place.clone()),
        })
    }

    /// The same with only the names of people, for whom it calls, and with
    /// nothing filled in, for whether it calls everyone. A gap keeps the words
    /// around the others apart.
    pub fn fill_calls(&self, text: &str, task: Option<&TaskNow>) -> [String; 2] {
        let gap = || Some(" ".to_owned());
        let person = self.person.as_ref().filter(|it| !it.is_rule);
        let names = fill_in(text, |word| match word {
            RuleWord::Owner => task.map(|it| first_name(&it.owner)),
            RuleWord::Person => person.map(|it| first_name(&it.name)),
            _ => gap(),
        });
        [names, fill_in(text, |_| gap())]
    }
}

#[derive(FromRow)]
struct Said {
    body: String,
    #[sqlx(flatten)]
    person: Person,
}

async fn place(change: &mut Change<'_>, home: RuleHome) -> Result<String> {
    let place = "
        SELECT '#' || name FROM conversations WHERE workspace_id = $1 AND id = $2
        UNION ALL SELECT name FROM projects WHERE workspace_id = $1 AND id = $3
    ";
    let (conversation, project) = columns(home);
    let query = sqlx::query_scalar(place).bind(change.workspace_id());
    let query = query.bind(conversation.map(i64::from));
    let query = query.bind(project.map(i64::from));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

fn first_name(name: &str) -> String {
    name.split_whitespace().next().unwrap_or(name).to_owned()
}

/// Cuts a text that is too long for its place, as the application does.
pub fn cut(text: &str, most: usize) -> String {
    let text = limits::clean_text(text);
    if limits::fits(text, most) {
        return text.to_owned();
    }
    let kept: String = text.chars().take(most - 1).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about() -> About {
        About {
            subject: RunSubject::Unknown,
            message: Some("@semua tolong".to_owned()),
            person: Some(Person {
                id: 1,
                name: "Rani Putri".to_owned(),
                is_rule: false,
            }),
            place: "#umum".to_owned(),
        }
    }

    #[test]
    fn only_names_of_people_call_someone() {
        let text = "@{nama} menulis {pesan} di {tempat}{tugas}";
        let about = about();
        assert_eq!(
            about.fill(text, None),
            "@Rani menulis @semua tolong di #umum"
        );
        let [names, typed] = about.fill_calls(text, None);
        assert!(!names.contains("semua"));
        assert!(names.starts_with("@Rani menulis"));
        assert!(!typed.contains("Rani") && !typed.contains("semua"));
    }

    #[test]
    fn a_rule_never_calls_by_the_name_of_another() {
        let mut about = about();
        if let Some(person) = &mut about.person {
            (person.name, person.is_rule) = ("semua orang".to_owned(), true);
        }
        assert_eq!(about.fill("@{nama}", None), "@semua orang");
        assert!(!about.fill_calls("@{nama}", None).concat().contains("semua"));
    }

    #[test]
    fn a_long_text_is_cut() {
        assert_eq!(cut(" abcde ", 5), "abcde");
        assert_eq!(cut("abc def", 5), "abc…");
    }
}
