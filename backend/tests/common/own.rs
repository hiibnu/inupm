//! What a member keeps for themselves, messages that wait, and teams.

use std::time::Duration;

use inupm_protocol::{
    Approval, ApprovalId, ChatChoice, Command, ConversationId, Draft, DraftPlace, MemberId,
    MessageId, NewMessage, NewScheduled, NewTeam, Record, RecordKey, SavedView, Scheduled, Section,
    SectionId, Seq, Settings, Team, TeamId, Timestamp, ViewId, ViewPlace,
};
use inupm_server::run_due;
use sqlx::PgPool;
use time::OffsetDateTime;

use super::{Copy, Person, World, content};

pub fn section_id() -> SectionId {
    content().into()
}

pub fn view_id() -> ViewId {
    content().into()
}

pub fn team_id() -> TeamId {
    content().into()
}

pub const SECOND: i64 = 1000;
pub const DAY: i64 = 24 * 60 * 60 * SECOND;

/// This many milliseconds from now.
pub fn ahead(millis: i64) -> Timestamp {
    let now = OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000;
    Timestamp::from_unix_millis(i64::try_from(now).unwrap() + millis)
}

pub fn moment(at: Timestamp) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(at.unix_millis()) * 1_000_000).unwrap()
}

/// Everything that is due at this time, done by another worker than that of the
/// server.
pub async fn due_at(pool: &PgPool, at: Timestamp) {
    run_due(pool, moment(at)).await.unwrap();
}

pub fn schedules(message: NewMessage, at: Timestamp) -> Command {
    Command::Schedule(NewScheduled { message, at })
}

pub fn sends_now(message: MessageId) -> Command {
    Command::SendScheduled { message }
}

pub fn stars(conversation: ConversationId, is_starred: bool) -> Command {
    Command::SetStar {
        conversation,
        is_starred,
    }
}

pub fn puts(conversation: ConversationId, section: Option<SectionId>) -> Command {
    Command::PutInSection {
        conversation,
        section,
    }
}

pub fn creates_section(id: SectionId, name: &str) -> Command {
    let name = name.to_owned();
    Command::CreateSection { id, name }
}

pub fn new_view(place: ViewPlace, name: &str) -> SavedView {
    SavedView {
        id: view_id(),
        place,
        name: name.to_owned(),
        setup: "papan|status".to_owned(),
    }
}

pub fn new_team(name: &str, members: &[MemberId]) -> NewTeam {
    NewTeam {
        id: team_id(),
        name: name.to_owned(),
        members: members.to_vec(),
    }
}

pub fn drafts(place: DraftPlace, text: &str, over: Option<Seq>) -> Command {
    Command::SetDraft {
        place,
        text: text.to_owned(),
        written_at: ahead(0),
        over,
    }
}

pub fn in_chat(id: ConversationId) -> DraftPlace {
    DraftPlace::Conversation { id }
}

macro_rules! of_copy {
    ($name:ident, $id:ident: $of:ty, $key:expr, $kind:ident) => {
        pub fn $name(&self, $id: $of) -> Option<&$kind> {
            match self.records.get(&$key)? {
                Record::$kind(it) => Some(it),
                _ => None,
            }
        }
    };
}

impl Copy {
    of_copy!(
        choice,
        conversation: ConversationId,
        RecordKey::ChatChoice { conversation },
        ChatChoice
    );
    of_copy!(section, id: SectionId, RecordKey::Section { id }, Section);
    of_copy!(view, id: ViewId, RecordKey::SavedView { id }, SavedView);
    of_copy!(team, id: TeamId, RecordKey::Team { id }, Team);
    of_copy!(approval, id: ApprovalId, RecordKey::Approval { id }, Approval);
    of_copy!(draft, place: DraftPlace, RecordKey::Draft { place }, Draft);
    of_copy!(
        waiting,
        message: MessageId,
        RecordKey::Scheduled { message },
        Scheduled
    );

    pub fn settings(&self) -> Settings {
        match self.records.get(&RecordKey::Settings) {
            Some(Record::Settings(it)) => it.clone(),
            _ => Settings::default(),
        }
    }

    /// Names from top to bottom.
    pub fn sections(&self) -> Vec<&str> {
        let sections = self.records.values().filter_map(|it| match it {
            Record::Section(it) => Some(it),
            _ => None,
        });
        let mut sections: Vec<_> = sections.collect();
        sections.sort_by_key(|it| it.rank);
        sections.into_iter().map(|it| it.name.as_str()).collect()
    }
}

impl Person {
    pub async fn make_section(&self, name: &str) -> SectionId {
        let id = section_id();
        let sent = super::batch(vec![creates_section(id, name)]);
        let answer = self.send(&sent).await;
        assert_eq!(answer.outcome, inupm_protocol::Outcome::Accepted);
        let known = answer.replaced_sections.first();
        known.map_or(id, |it| it.to)
    }

    pub async fn make_team(&self, name: &str, members: &[MemberId]) -> TeamId {
        let new = new_team(name, members);
        let id = new.id;
        self.act(Command::CreateTeam(new)).await;
        id
    }

    /// Plans words for tomorrow.
    pub async fn plan_words(&self, conversation: ConversationId, body: &str) -> MessageId {
        let new = NewMessage::text(super::message_id(), conversation, body);
        let id = new.id;
        self.act(schedules(new, ahead(DAY))).await;
        id
    }
}

/// Keepers whose counter is not what adding everything up again says.
const DRIFTED: &str = "
    WITH every_one AS (
        SELECT t.workspace_id, coalesce(p.keeper_id, 0) AS keeper_id, t.held_bytes
            + coalesce((SELECT sum(part_bytes('task_steps', to_jsonb(s))) FROM task_steps s
                WHERE s.workspace_id = t.workspace_id AND s.task_id = t.id), 0)
            + coalesce((SELECT sum(part_bytes('task_values', to_jsonb(v))) FROM task_values v
                WHERE v.workspace_id = t.workspace_id AND v.task_id = t.id), 0)
            + coalesce((SELECT sum(part_bytes('task_tags', to_jsonb(g))) FROM task_tags g
                WHERE g.workspace_id = t.workspace_id AND g.task_id = t.id), 0)
            + coalesce((SELECT sum(part_bytes('task_files', to_jsonb(f))) FROM task_files f
                WHERE f.workspace_id = t.workspace_id AND f.task_id = t.id), 0)
            + 80 * (SELECT count(*) FROM task_helpers h
                WHERE h.workspace_id = t.workspace_id AND h.task_id = t.id)
            + 80 * (SELECT count(*) FROM task_relations r
                WHERE r.workspace_id = t.workspace_id AND t.id IN (r.low_id, r.high_id)) AS bytes
        FROM tasks t JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
        WHERE t.deleted_at IS NULL
        UNION ALL
        SELECT t.workspace_id, coalesce(p.keeper_id, 0), 200 + 2 * octet_length(plans::text)
        FROM templates t JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
        WHERE t.deleted_at IS NULL
        UNION ALL
        SELECT d.workspace_id, coalesce(p.keeper_id, 0), 1000 + wire_bytes(d.title)
            + wire_bytes(d.body) + coalesce((
                SELECT sum(400 + wire_bytes(c.body) + coalesce(wire_bytes(c.passage), 0)
                    + coalesce((SELECT sum(200 + wire_bytes(a.body)) FROM doc_answers a
                        WHERE a.workspace_id = c.workspace_id AND a.comment_id = c.id), 0))
                FROM doc_comments c WHERE c.workspace_id = d.workspace_id AND c.doc_id = d.id
                    AND c.deleted_at IS NULL), 0)
        FROM docs d LEFT JOIN projects p
            ON p.workspace_id = d.workspace_id AND p.id = d.project_id
        WHERE d.deleted_at IS NULL
        UNION ALL
        SELECT g.workspace_id, 0, 400 + wire_bytes(g.title)
            + coalesce((SELECT sum(200 + wire_bytes(r.title) + wire_bytes(r.unit))
                FROM goal_results r WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id
                    AND NOT r.is_gone), 0)
            + coalesce((SELECT sum(700 + wire_bytes(c.note)) FROM check_ins c
                WHERE c.workspace_id = g.workspace_id AND c.goal_id = g.id
                    AND c.deleted_at IS NULL), 0)
            + 20 * (SELECT count(*) FROM goal_projects l
                WHERE l.workspace_id = g.workspace_id AND l.goal_id = g.id)
            + 20 * (SELECT count(*) FROM goal_tasks l
                WHERE l.workspace_id = g.workspace_id AND l.goal_id = g.id)
        FROM goals g WHERE g.deleted_at IS NULL
        UNION ALL
        SELECT workspace_id, 0, 400 + wire_bytes(name) + octet_length(plan::text)
        FROM rules WHERE deleted_at IS NULL
        UNION ALL
        SELECT workspace_id, member_id, own_bytes('drafts', to_jsonb(d)) FROM drafts d
        UNION ALL
        SELECT workspace_id, author_id, own_bytes('scheduled_messages', to_jsonb(m))
        FROM scheduled_messages m
        UNION ALL
        SELECT workspace_id, member_id, own_bytes('saved_views', to_jsonb(v)) FROM saved_views v
    ), added AS (
        SELECT workspace_id, keeper_id, sum(bytes) AS bytes FROM every_one GROUP BY 1, 2
    )
    SELECT count(*) FROM added FULL JOIN held_bytes USING (workspace_id, keeper_id)
    WHERE coalesce(bytes, 0) <> coalesce(used_bytes, 0)";

impl World {
    pub async fn counts_every_byte(&self) {
        let used = "SELECT count(*) FROM held_bytes WHERE used_bytes > 0";
        assert_ne!(self.number(used).await, 0);
        assert_eq!(self.number(DRIFTED).await, 0);
    }

    /// Waits until this is what the query counts.
    pub async fn until(&self, sql: &'static str, count: i64) {
        let wait = async {
            while self.number(sql).await != count {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let wait = tokio::time::timeout(super::PATIENCE, wait).await;
        let last = self.number(sql).await;
        assert!(wait.is_ok(), "{last}, never {count}: {sql}");
    }
}
