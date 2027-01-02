//! Rules, and what they did, as sentences.

use gpui_kit::SharedString;
use inupm_domain::{
    Condition, ConversationId, Deed, Effect, Failure, MemberId, Moment, ProjectId, Rule, RuleHome,
    RulePlan, RuleRest, RuleSubject, StageId, TagId, Trigger, Weekdays, Workspace,
};
use inupm_tasks::weekday_names;
use inupm_ui::{
    moment_label, plan_label, priority_label, stage_label, text, text_with, text_with_all,
};

pub fn person(id: MemberId, data: &Workspace) -> SharedString {
    match data.member(id) {
        Some(_) if id == data.me() => text("rule.you"),
        Some(member) => (&member.name).into(),
        None => text("rule.someone_gone"),
    }
}

/// What is missing on this computer is gone. A server also leaves out what the
/// current member may not see, and does not say which of the two it is.
fn missing(gone: &str, unseen: &str, data: &Workspace) -> SharedString {
    text(if data.is_on_server() { unseen } else { gone })
}

pub fn chat_name(id: ConversationId, data: &Workspace) -> SharedString {
    let chat = data.conversation(id).filter(|chat| data.can_see(chat));
    chat.map_or_else(
        || missing("rule.channel_gone", "rule.channel_unseen", data),
        |chat| chat.title().into(),
    )
}

pub fn project_name(id: ProjectId, data: &Workspace) -> SharedString {
    let project = data.project(id);
    project.map_or_else(
        || missing("rule.project_gone", "rule.project_unseen", data),
        |it| (&it.name).into(),
    )
}

pub fn stage_name(id: StageId, data: &Workspace) -> SharedString {
    let stage = data.stage(id);
    stage.map_or_else(|| text("rule.status_gone"), stage_label)
}

pub fn tag_name(id: TagId, data: &Workspace) -> SharedString {
    let tag = data.tag(id);
    tag.map_or_else(|| text("rule.tag_gone"), |tag| (&tag.name).into())
}

pub fn home_name(home: RuleHome, data: &Workspace) -> SharedString {
    match home {
        RuleHome::Channel(id) => chat_name(id, data),
        RuleHome::Project(id) => project_name(id, data),
    }
}

/// `09.30`, whatever the day.
pub fn clock_time(minute: u32) -> SharedString {
    moment_label(Moment::new(0, minute / 60, minute % 60))
}

fn time_words(days: Weekdays, minute: u32) -> SharedString {
    let time = clock_time(minute);
    if days.iter().eq(0..7) {
        return text_with("rule.when_daily", "time", &time);
    }
    if days.iter().eq(0..5) {
        return text_with("rule.when_work_days", "time", &time);
    }
    let mut chosen = days.iter();
    let days = match (chosen.next(), chosen.next()) {
        (Some(only), None) => text(&format!("date.weekday_name_{only}")).into(),
        _ => weekday_names(days),
    };
    text_with_all("rule.when_time", &[("days", &days), ("time", &time)])
}

pub fn trigger_words(trigger: &Trigger, data: &Workspace) -> SharedString {
    match trigger {
        Trigger::Status(to) => text_with("rule.when_status", "status", &stage_name(*to, data)),
        Trigger::Created => text("rule.when_created"),
        Trigger::Late => text("rule.when_late"),
        Trigger::Tagged(tag) => text_with("rule.when_tagged", "tag", &tag_name(*tag, data)),
        Trigger::Words(words) => {
            let words: Vec<_> = words.iter().map(|word| format!("“{word}”")).collect();
            let words = words.join(&format!(" {} ", text("rule.or")));
            text_with("rule.when_words", "words", &words)
        }
        Trigger::Joined => text("rule.when_joined"),
        Trigger::Time { days, minute } => time_words(*days, *minute),
    }
}

pub fn condition_words(condition: Condition, data: &Workspace) -> SharedString {
    match condition {
        Condition::Owner(id) => text_with("rule.if_owner", "person", &person(id, data)),
        Condition::Priority(it) => text_with("rule.if_priority", "priority", &priority_label(it)),
        Condition::Tag(id) => text_with("rule.if_tag", "tag", &tag_name(id, data)),
        Condition::Author(id) => text_with("rule.if_author", "person", &person(id, data)),
    }
}

fn deed_words(deed: &Deed, data: &Workspace) -> SharedString {
    match deed {
        Deed::Post { chat, .. } => text_with("rule.do_post", "place", &chat_name(*chat, data)),
        Deed::MakeTask { project, owner, .. } => {
            let (project, person) = (project_name(*project, data), person(*owner, data));
            text_with_all(
                "rule.do_task",
                &[("project", &project), ("person", &person)],
            )
        }
        Deed::Assign(to) => text_with("rule.do_assign", "person", &person(*to, data)),
        Deed::Status(to) => text_with("rule.do_status", "status", &stage_name(*to, data)),
        Deed::Tag(tag) => text_with("rule.do_tag", "tag", &tag_name(*tag, data)),
        Deed::Ask { who, .. } => text_with("rule.do_ask", "person", &person(*who, data)),
        Deed::Tell { who, .. } => text_with("rule.do_tell", "person", &person(*who, data)),
    }
}

/// The whole rule: "Ketika …, kalau …, maka …".
pub fn rule_sentence(plan: &RulePlan, data: &Workspace) -> SharedString {
    let trigger = trigger_words(&plan.trigger, data);
    let conditions = plan.conditions.iter();
    let conditions: Vec<_> = conditions.map(|it| condition_words(*it, data)).collect();
    let conditions = conditions.join(&format!(" {} ", text("rule.and")));
    let deeds: Vec<_> = plan.deeds.iter().map(|it| deed_words(it, data)).collect();
    let deeds = deeds.join(&format!(", {} ", text("rule.then")));
    let key = if conditions.is_empty() {
        "rule.sentence"
    } else {
        "rule.sentence_if"
    };
    let values = [
        ("trigger", &*trigger),
        ("conditions", &conditions),
        ("deeds", &deeds),
    ];
    text_with_all(key, &values)
}

/// What set a rule off.
pub fn subject_words(subject: RuleSubject, data: &Workspace) -> SharedString {
    match subject {
        RuleSubject::Task(id) => data.task(id).map_or_else(
            || missing("rule.task_gone", "rule.task_unseen", data),
            |task| format!("{} {}", task.key, task.title).into(),
        ),
        RuleSubject::Message(path) => match data.readable(path) {
            Some(message) => {
                let name = inupm_ui::actor_name(message.author, data);
                let words = short(&message.text());
                text_with_all("rule.said", &[("name", &name), ("text", &words)])
            }
            None if data.is_on_server() && data.is_visible(path.chat) => {
                text_with("rule.message_in", "place", &chat_name(path.chat, data))
            }
            None => missing("rule.message_gone", "rule.message_unseen", data),
        },
        RuleSubject::Person(_, id) => text_with("rule.joined", "person", &person(id, data)),
        RuleSubject::Clock(at) => plan_label(at, data.now()),
    }
}

/// Whether there is somewhere to go for what set a rule off. A message that is
/// not here yet comes from the server.
pub fn leads_somewhere(subject: RuleSubject, data: &Workspace) -> bool {
    match subject {
        RuleSubject::Task(id) => data.task(id).is_some(),
        RuleSubject::Message(path) => {
            data.readable(path).is_some() || data.is_on_server() && data.is_visible(path.chat)
        }
        RuleSubject::Person(..) | RuleSubject::Clock(_) => false,
    }
}

/// As whom a server runs a rule, and nothing on this computer alone.
pub fn runner_name(rule: &Rule, data: &Workspace) -> Option<SharedString> {
    data.is_on_server().then(|| person(rule.runs_as, data))
}

/// Why a rule rests, and what wakes it.
pub fn rest_words(rule: &Rule, data: &Workspace) -> Option<SharedString> {
    let person = person(rule.runs_as, data);
    Some(match data.rule_rest(rule)? {
        RuleRest::Archived => text("rule.rests_archived"),
        RuleRest::Left => text_with("rule.rests_left", "person", &person),
        RuleRest::Guest => text_with("rule.rests_guest", "person", &person),
        RuleRest::Outside => text_with("rule.rests_outside", "person", &person),
    })
}

/// What a deed did or would do.
pub fn effect_words(effect: &Effect, data: &Workspace) -> SharedString {
    match effect {
        Effect::Posted { chat, text, .. } => {
            let place = chat_name(*chat, data);
            text_with_all("rule.did_post", &[("place", &place), ("text", text)])
        }
        Effect::Made {
            project,
            title,
            owner,
            task,
        } => {
            let known = task.and_then(|id| data.task(id));
            let title = known.map_or_else(
                || title.to_string(),
                |task| format!("{} {}", task.key, task.title),
            );
            let (project, person) = (project_name(*project, data), person(*owner, data));
            let values = [
                ("project", &*project),
                ("person", &*person),
                ("text", &title),
            ];
            text_with_all("rule.did_task", &values)
        }
        Effect::Assigned { to, .. } => text_with("rule.did_assign", "person", &person(*to, data)),
        Effect::Moved { to, .. } => text_with("rule.did_status", "status", &stage_name(*to, data)),
        Effect::Tagged { tag, .. } => text_with("rule.did_tag", "tag", &tag_name(*tag, data)),
        Effect::Asked { who, title, .. } => {
            let person = person(*who, data);
            text_with_all("rule.did_ask", &[("person", &person), ("text", title)])
        }
        Effect::Told { who, text } => {
            let person = person(*who, data);
            text_with_all("rule.did_tell", &[("person", &person), ("text", text)])
        }
    }
}

pub fn failure_words(failure: Failure) -> SharedString {
    text(match failure {
        Failure::ClosedChat => "rule.no_channel",
        Failure::NoProject => "rule.no_project",
        Failure::NoPerson => "rule.no_person",
        Failure::NoTask => "rule.no_task",
        Failure::NoStage => "rule.no_status",
        Failure::NoTag => "rule.no_tag",
        Failure::AlreadySo => "rule.already_so",
        Failure::Other => "rule.no_reason",
    })
}

fn short(words: &str) -> String {
    const MOST: usize = 90;
    let words = inupm_domain::markup::one_line(words);
    if words.chars().count() <= MOST {
        return words;
    }
    let start: String = words.chars().take(MOST).collect();
    format!("{}…", start.trim_end())
}
