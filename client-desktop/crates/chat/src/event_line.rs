//! The quiet line about a change of the conversation itself, or about what
//! happened outside.

use gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div, rems,
};
use inupm_domain::{
    Call, CallEnd, CallId, CallState, ChatLine, MemberId, Message, Posting, Push, Workspace,
};
use inupm_ui::{
    TypeScale, actor_name, length_label, moment_label, plan_label, text, text_count, text_with,
    text_with_all,
};

use crate::message_row::LANE;

/// How many people the line of a call names.
const NAMED: usize = 4;

/// Stands on the lanes of the messages around it, without a menu. `below` is
/// what can be done with a call or a meeting.
pub fn event_line(
    message: &Message,
    event: &ChatLine,
    below: Option<AnyElement>,
    data: &Workspace,
    cx: &App,
) -> impl IntoElement + use<> {
    let words = event_text(message.author, event, data);
    let time = moment_label(message.at);
    let theme = cx.theme();
    let commit = match event {
        ChatLine::Push(push) => Some(commit_row(message, push, cx)),
        _ => None,
    };
    let is_running = matches!(event, ChatLine::Call(id) if runs(*id, data));
    let tint = if is_running {
        theme.link
    } else {
        theme.muted_foreground
    };
    h_flex()
        .id(("event", message.id.0))
        .test_support()
        .aria_label(format!("{words}, {time}"))
        .w_full()
        .items_start()
        .gap_3()
        .px_6()
        .pt_3()
        .pb_1()
        .type_meta()
        .text_color(theme.muted_foreground)
        .child(
            div()
                .flex()
                .flex_none()
                .justify_center()
                .w(rems(LANE))
                .pt_0p5()
                .child(Icon::new(icon(event, data)).small().text_color(tint)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(
                    h_flex()
                        .min_w_0()
                        .items_start()
                        .gap_2()
                        .child(div().min_w_0().tabular().child(words))
                        .child(div().flex_none().tabular().child(time)),
                )
                .children(commit)
                .children(below),
        )
}

/// The last commit of a push. Its words came from outside, so they stay plain.
fn commit_row(message: &Message, push: &Push, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let head = SharedString::from(push.short_head().to_owned());
    let open = push.page().map(|page| {
        Button::new(("open-commit", message.id.0))
            .small()
            .ghost()
            .label(text("line.open_commit"))
            .on_click(move |_, _, cx| cx.open_url(&page))
    });
    let label = text_with_all(
        "line.last_commit",
        &[("head", &head), ("title", &push.title)],
    );
    h_flex()
        .id(("commit", message.id.0))
        .test_support()
        .aria_label(label)
        .min_w_0()
        .gap_2()
        .child(
            div()
                .flex_none()
                .font_family(theme.mono_font_family.clone())
                .child(head),
        )
        .child(
            div()
                .min_w_0()
                .text_color(theme.foreground)
                .child(SharedString::from(&push.title)),
        )
        .children(open)
        .into_any_element()
}

fn runs(call: CallId, data: &Workspace) -> bool {
    data.call(call).is_some_and(Call::is_running)
}

fn icon(event: &ChatLine, data: &Workspace) -> AppIcon {
    match event {
        ChatLine::Renamed { .. } | ChatLine::Described(_) | ChatLine::PurposeChanged => {
            AppIcon::Pencil
        }
        ChatLine::Closed(true) => AppIcon::Lock,
        ChatLine::Closed(false) => AppIcon::Hash,
        ChatLine::Posting(_) => AppIcon::MessageCircle,
        ChatLine::Project(_) | ChatLine::ProjectUnseen => AppIcon::FolderKanban,
        ChatLine::Archived(_) => AppIcon::Archive,
        ChatLine::Joined | ChatLine::Added(_) => AppIcon::UserRoundPlus,
        ChatLine::Left | ChatLine::Removed(_) => AppIcon::LogOut,
        ChatLine::Manager(..) => AppIcon::UserRoundCog,
        ChatLine::Call(id) => match data.call(*id).map(|call| call.state) {
            Some(CallState::Over(CallEnd::Unanswered | CallEnd::Declined)) => AppIcon::PhoneMissed,
            _ => AppIcon::Phone,
        },
        ChatLine::Meeting(_) => AppIcon::CalendarDays,
        ChatLine::TaskMade(..) => AppIcon::Workflow,
        ChatLine::Push(_) => AppIcon::GitBranch,
    }
}

/// What a line says about the change that `by` made.
pub fn event_text(by: MemberId, event: &ChatLine, data: &Workspace) -> SharedString {
    let who = if by == data.me() {
        text("line.you")
    } else {
        name(by, data)
    };
    let say = |key: &str, more: &[(&str, &str)]| {
        let mut values = vec![("who", &*who)];
        values.extend_from_slice(more);
        text_with_all(key, &values)
    };
    match event {
        ChatLine::Renamed { from, to } => say("line.renamed", &[("from", from), ("to", to)]),
        ChatLine::Described(words) if words.is_empty() => say("line.undescribed", &[]),
        ChatLine::Described(words) => say("line.described", &[("text", words)]),
        ChatLine::PurposeChanged => say("line.purpose_changed", &[]),
        ChatLine::Closed(true) => say("line.closed", &[]),
        ChatLine::Closed(false) => say("line.opened", &[]),
        ChatLine::Posting(Posting::Everyone) => say("line.everyone_writes", &[]),
        ChatLine::Posting(Posting::Managers) => say("line.managers_write", &[]),
        ChatLine::Project(project) => match project.and_then(|id| data.project(id)) {
            Some(project) => say("line.linked", &[("project", &project.name)]),
            None => say("line.unlinked", &[]),
        },
        ChatLine::ProjectUnseen => say("line.linked_unseen", &[]),
        ChatLine::Archived(true) => say("line.archived", &[]),
        ChatLine::Archived(false) => say("line.restored", &[]),
        ChatLine::Joined => say("line.joined", &[]),
        ChatLine::Left => say("line.left", &[]),
        ChatLine::Added(people) => say("line.added", &[("people", &names(people, data))]),
        ChatLine::Removed(person) => say("line.removed", &[("person", &other(*person, data))]),
        ChatLine::Manager(person, true) => {
            say("line.manager", &[("person", &other(*person, data))])
        }
        ChatLine::Manager(person, false) => {
            say("line.no_manager", &[("person", &other(*person, data))])
        }
        ChatLine::Call(id) => match data.call(*id) {
            Some(call) => call_text(call, &who, data),
            None => say("line.calls", &[]),
        },
        ChatLine::TaskMade(id, shared) => {
            // The title may have changed since, and the task may be gone.
            let task = data.task(*id);
            let key = task.map_or(&shared.key, |task| &task.key);
            let title = task.map_or(&shared.title, |task| &task.title);
            if key.is_empty() {
                return say("line.task_made_unseen", &[]);
            }
            say("line.task_made", &[("key", key), ("title", title)])
        }
        ChatLine::Push(push) => {
            let values = [
                ("who", &*push.by),
                ("count", &push.commits.to_string()),
                ("branch", &push.branch),
                ("repository", &push.repository),
            ];
            let key = match push.commits {
                1 => "line.pushed_one",
                _ => "line.pushed",
            };
            text_with_all(key, &values)
        }
        ChatLine::Meeting(id) => {
            let Some(meeting) = data.any_meeting(*id) else {
                return who;
            };
            let title = ("title", &*meeting.title);
            if meeting.is_cancelled {
                // Not always whoever planned it, and nothing tells who it was.
                return say("line.no_meeting", &[title]);
            }
            let at = plan_label(meeting.at, data.now());
            say("line.meeting", &[title, ("at", &at)])
        }
    }
}

fn call_text(call: &Call, who: &str, data: &Workspace) -> SharedString {
    let end = match call.state {
        CallState::Ringing | CallState::Coming => return text_with("line.calls", "who", who),
        CallState::Running => {
            let people: Vec<_> = call.people.iter().map(|it| it.member).collect();
            let people = names(&people, data);
            return text_with_all("line.call_runs", &[("who", who), ("people", &people)]);
        }
        CallState::Over(end) => end,
    };
    match end {
        CallEnd::Unanswered if call.by == data.me() => text("line.call_unanswered"),
        CallEnd::Unanswered => text_with("line.call_missed", "who", who),
        CallEnd::Declined if call.by == data.me() => text("line.call_refused"),
        CallEnd::Declined => text_with("line.call_declined", "who", who),
        CallEnd::Talked => {
            let time = length_label(call.minutes(data.now()));
            let people = names(&call.guests, data);
            let meeting = call.meeting.and_then(|id| data.any_meeting(id));
            let values = [("time", &*time), ("people", &*people)];
            match meeting {
                Some(meeting) => {
                    let [time, people] = values;
                    let title = ("title", &*meeting.title);
                    text_with_all("line.meeting_over", &[title, time, people])
                }
                None => text_with_all("line.call_over", &values),
            }
        }
    }
}

fn name(id: MemberId, data: &Workspace) -> SharedString {
    actor_name(id, data)
}

/// Someone in the middle of a sentence.
fn other(id: MemberId, data: &Workspace) -> SharedString {
    if id == data.me() {
        text("line.you_there")
    } else {
        name(id, data)
    }
}

fn names(people: &[MemberId], data: &Workspace) -> SharedString {
    let named = if people.len() > NAMED + 1 {
        NAMED
    } else {
        people.len()
    };
    let mut all: Vec<_> = people[..named].iter().map(|id| other(*id, data)).collect();
    if people.len() > named {
        let more = (people.len() - named) as u64;
        all.push(text_count("line.one_other", "line.others", more));
    }
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            text_with_all("line.and", &[("names", &rest.join(", ")), ("last", last)])
        }
        Some((only, _)) => only.clone(),
        None => text_with("channel.members", "count", "0"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use inupm_domain::mock;

    use super::*;

    #[test]
    fn a_push_names_who_pushed_and_not_who_connected_it() {
        let data = mock::workspace();
        let push = |commits| {
            ChatLine::Push(Arc::new(Push {
                repository: "studioalva-dev/gudang".into(),
                branch: "main".into(),
                commits,
                head: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678".into(),
                title: "Perbaiki cetak struk".into(),
                by: "sari-dev".into(),
            }))
        };
        // The language of a test is whatever another one chose.
        for (count, number) in [(3, "3 commit"), (1, "1 commit")] {
            let words = event_text(data.me(), &push(count), &data);
            for part in ["sari-dev ", number, " main ", "studioalva-dev/gudang"] {
                assert!(words.contains(part), "{words}");
            }
            assert!(!words.contains('%'), "{words}");
            assert!(!words.contains(&*text("line.you")), "{words}");
        }
    }
}
