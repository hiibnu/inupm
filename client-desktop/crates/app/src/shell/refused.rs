//! What someone reads when the server did not take a change of theirs.

use gpui_kit::{
    App, Entity, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt, Window,
    component::{ActiveTheme, WindowExt, button::Button, notification::Notification, v_flex},
    div, rems,
};
use inupm_domain::sync::{Refused, Unsent};
use inupm_protocol::{ChannelField, Command, ProjectField, RefusalReason, TaskField, limits};
use inupm_ui::{copy_words, notice, text, text_with};

use crate::remote::Remote;

/// In characters. The button copies all of it.
const PREVIEW: usize = 160;

pub(super) fn tell_refused(
    refused: &Refused,
    words: &[Unsent],
    remote: &Entity<Remote>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut commands = refused.batches.iter().flat_map(|batch| &batch.commands);
    let first = commands.find(|it| {
        let is_mark = matches!(
            it,
            Command::MarkRead { .. } | Command::MarkUnread { .. } | Command::MarkThreadRead { .. }
        );
        !is_mark
    });
    let first = first.cloned();
    let reason = refused.reason;
    let title = move || {
        let (what, why) = (what(first.as_ref()), why(first.as_ref(), reason));
        SharedString::from(format!("{what} {why}"))
    };
    if words.is_empty() {
        // Nobody may be looking while their change is taken back.
        window.push_notification(notice(title).autohide(false), cx);
    } else {
        window.push_notification(with_words(title, words.to_vec(), remote), cx);
    }
}

/// Names what did not happen.
fn what(command: Option<&Command>) -> SharedString {
    text(match command {
        Some(Command::CreateChannel(new)) => {
            return text_with("server.refused_channel", "name", &new.name);
        }
        Some(Command::ChangeChannel {
            to: ChannelField::Name { value },
            ..
        }) => return text_with("server.refused_channel_name", "name", value),
        Some(Command::ChangeChannel { .. }) => "server.refused_channel_change",
        Some(Command::StartChat { .. }) => "server.refused_chat",
        Some(
            Command::AddToChannel { .. }
            | Command::RemoveFromChannel { .. }
            | Command::SetManager { .. },
        ) => "server.refused_people",
        Some(Command::SendMessage { .. }) => "server.refused_message",
        Some(Command::EditMessage { .. }) => "server.refused_edit",
        Some(Command::PinMessage { .. }) => "server.refused_pin",
        Some(Command::SaveMessage { .. }) => "server.refused_save",
        Some(Command::React { .. } | Command::ReactToComment { .. }) => "server.refused_reaction",
        Some(Command::SetAccess { .. }) => "server.refused_access",
        Some(Command::DeactivateMember { .. }) => "server.refused_deactivate",
        Some(Command::RestoreMember { .. }) => "server.refused_restore",
        Some(Command::ChangeProfile { .. }) => "server.refused_profile",
        Some(Command::RenameWorkspace { .. }) => "server.refused_rename",
        Some(Command::CreateTask(_)) => "server.refused_task",
        Some(command) => return what_of_work(command),
        None => "server.refused_change",
    })
}

/// The same for projects and all that belongs to tasks.
fn what_of_work(command: &Command) -> SharedString {
    text(match command {
        Command::CreateProject(new) => {
            return text_with("server.refused_project", "name", &new.name);
        }
        Command::ChangeProject {
            to: ProjectField::Name { value },
            ..
        } => return text_with("server.refused_project_name", "name", value),
        Command::ChangeProject { .. } => "server.refused_project_change",
        Command::AddStage(new) => {
            return text_with("server.refused_stage", "name", &new.name);
        }
        Command::ChangeStage { .. }
        | Command::PlaceStage { .. }
        | Command::DeleteStage { .. }
        | Command::RestoreStage { .. } => "server.refused_stage_change",
        Command::AddField(new) => {
            return text_with("server.refused_field", "name", &new.name);
        }
        Command::ChangeField { .. }
        | Command::PlaceField { .. }
        | Command::DeleteField { .. }
        | Command::RestoreField { .. }
        | Command::AddOption { .. }
        | Command::ChangeOption { .. }
        | Command::DeleteOption { .. }
        | Command::RestoreOption { .. } => "server.refused_field_change",
        Command::CreateTag { name, .. } => {
            return text_with("server.refused_tag", "name", name);
        }
        Command::ChangeTag { .. }
        | Command::MergeTag { .. }
        | Command::DeleteTag { .. }
        | Command::RestoreTag { .. } => "server.refused_tag_change",
        Command::TagTask { .. } => "server.refused_tagging",
        Command::SetHelper { .. } => "server.refused_helper",
        Command::CreateTasks { .. } => "server.refused_tasks",
        Command::MoveTask { .. } => "server.refused_move",
        Command::Relate { .. } => "server.refused_relation",
        Command::AddStep { .. } => "server.refused_step",
        Command::ChangeStep { .. }
        | Command::PlaceStep { .. }
        | Command::DeleteStep { .. }
        | Command::RestoreStep { .. } => "server.refused_step_change",
        Command::ChangeTask {
            to: TaskField::Whole { .. },
            ..
        } => "server.refused_part",
        Command::AddComment(_) => "server.refused_comment",
        Command::EditComment { .. } => "server.refused_comment_edit",
        Command::DeleteComment { .. } | Command::RestoreComment { .. } => {
            "server.refused_comment_change"
        }
        Command::AddTaskFiles { .. } => "server.refused_task_files",
        Command::RemoveTaskFile { .. } | Command::RestoreTaskFile { .. } => {
            "server.refused_task_file"
        }
        Command::LinkMessage { .. } => "server.refused_link",
        Command::SaveTemplate(new) => {
            return text_with("server.refused_template", "name", &new.name);
        }
        Command::RenameTemplate { .. }
        | Command::DeleteTemplate { .. }
        | Command::RestoreTemplate { .. } => "server.refused_template_change",
        Command::ChangeTask { .. }
        | Command::PlaceTask { .. }
        | Command::DeleteTask { .. }
        | Command::RestoreTask { .. } => "server.refused_task_change",
        _ => "server.refused_change",
    })
}

fn why(command: Option<&Command>, reason: RefusalReason) -> SharedString {
    let is_about_access = matches!(
        command,
        Some(
            Command::SetAccess { .. }
                | Command::DeactivateMember { .. }
                | Command::RestoreMember { .. }
        )
    );
    text(match (reason, command) {
        (RefusalReason::Unavailable, _) if is_about_access => "server.why_people",
        // Each of the two would have been fine alone.
        (RefusalReason::Unavailable, Some(Command::Relate { .. })) => "server.why_relation",
        (
            RefusalReason::Unavailable,
            Some(Command::ChangeTask {
                to: TaskField::Whole { .. },
                ..
            }),
        ) => "server.why_part",
        (RefusalReason::Unavailable, Some(Command::DeleteStage { .. })) => "server.why_stage",
        (RefusalReason::Unavailable, Some(Command::MoveTask { .. })) => "server.why_move",
        (RefusalReason::Unavailable, _) => "server.why_unavailable",
        (RefusalReason::Invalid, _) => "server.why_invalid",
        (RefusalReason::Taken, _) => "server.why_taken",
        (RefusalReason::Full, Some(Command::PinMessage { .. })) => {
            return text_with("server.why_pins", "count", &limits::PINS.to_string());
        }
        (RefusalReason::Full, Some(Command::SaveMessage { .. })) => {
            return text_with("server.why_saved", "count", &limits::SAVED.to_string());
        }
        (RefusalReason::Full, Some(Command::SaveTemplate(_))) => {
            return text_with(
                "server.why_templates",
                "count",
                &limits::TEMPLATES.to_string(),
            );
        }
        (RefusalReason::Full, _) => "server.why_full",
        (RefusalReason::Unsupported | RefusalReason::Unknown, _) => "server.why_unsupported",
    })
}

/// Says something about words and hands them back. It stays until someone
/// decides, and until they are copied they stay on the disk as well.
pub(super) fn with_words(
    title: impl Fn() -> SharedString + 'static,
    words: Vec<Unsent>,
    remote: &Entity<Remote>,
) -> Notification {
    let all = words.iter().map(|it| it.text.as_str());
    let all: Vec<_> = all.filter(|it| !it.is_empty()).collect();
    let all = all.join("\n\n");
    let short: SharedString = match all.char_indices().nth(PREVIEW) {
        Some((end, _)) => format!("{}…", all[..end].trim_end()).into(),
        None => all.clone().into(),
    };
    let files = words.iter().flat_map(|it| &it.files);
    let files: Vec<_> = files.map(|it| it.name.as_str()).collect();
    let has_files = !files.is_empty();
    let files = SharedString::from(files.join(", "));
    let remote = remote.downgrade();
    Notification::new()
        .content(move |_, _, cx| {
            v_flex()
                .gap_2()
                .text_sm()
                .line_height(rems(1.25))
                .child(title())
                .child(
                    div()
                        .pl_3()
                        .border_l_2()
                        .border_color(cx.theme().border)
                        .text_color(cx.theme().muted_foreground)
                        .children((!short.is_empty()).then(|| div().child(short.clone())))
                        .children(has_files.then(|| {
                            div()
                                .id("refused-files")
                                .test_support()
                                .line_clamp(3)
                                .text_ellipsis()
                                .child(files.clone())
                        })),
                )
                .into_any_element()
        })
        .action(move |_, _, cx| {
            let (all, words, remote) = (all.clone(), words.clone(), remote.clone());
            if has_files {
                // A clipboard would hold the words only.
                return Button::new("write-again")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("server.write_again"))
                    .on_click(cx.listener(move |note, _, window, cx| {
                        // An error means that the application ends.
                        let back = remote.update(cx, |remote, cx| {
                            let back = words.iter().filter(|it| remote.go_on_with(it, cx));
                            back.count()
                        });
                        let sorry = notice(|| text("server.place_gone")).autohide(true);
                        if back.is_ok_and(|count| count == 0) {
                            window.push_notification(sorry, cx);
                        }
                        note.dismiss(window, cx);
                    }));
            }
            Button::new("copy-refused")
                .outline()
                .border_color(cx.theme().border)
                .label(text("server.copy"))
                .on_click(cx.listener(move |note, _, window, cx| {
                    copy_words(all.clone(), cx);
                    // An error means that the application ends.
                    _ = remote.update(cx, |remote, cx| remote.let_go(&words, cx));
                    note.dismiss(window, cx);
                }))
        })
}

#[cfg(test)]
mod tests {
    use inupm_protocol::{ConversationId, NewChannel};

    use super::*;

    #[test]
    fn a_channel_name_that_was_taken_meanwhile_is_named() {
        let id = ConversationId::new(7).expect("an ID");
        let make = Command::CreateChannel(NewChannel {
            id,
            name: "gudang".into(),
            description: String::new(),
            is_private: false,
            members: Vec::new(),
        });
        let rename = Command::ChangeChannel {
            conversation: id,
            to: ChannelField::Name {
                value: "gudang".into(),
            },
            only_if: None,
        };
        for command in [make, rename] {
            let words = what(Some(&command));
            assert!(words.contains("gudang"), "{words}");
            assert!(!words.contains("server."), "{words}");
            let reason = why(Some(&command), RefusalReason::Taken);
            assert_eq!(reason, text("server.why_taken"));
        }
    }

    #[test]
    fn what_belongs_to_tasks_has_words_of_its_own() {
        let task = 8_u64.try_into().expect("an ID");
        let other = 9_u64.try_into().expect("an ID");
        let relate = Command::Relate {
            task,
            other,
            kind: None,
            only_if: None,
        };
        let tag = Command::CreateTag {
            id: 5_u64.try_into().expect("an ID"),
            name: "gudang".into(),
            color: 1,
            private_in: None,
        };
        let comment = 10_u64.try_into().expect("an ID");
        let said = [
            Command::DeleteComment { comment },
            Command::RemoveTaskFile {
                task,
                file: 11_u64.try_into().expect("an ID"),
            },
        ];
        for command in [&relate, &tag].into_iter().chain(&said) {
            let words = what(Some(command));
            assert!(!words.contains("server."), "{words}");
            assert_ne!(words, text("server.refused_change"));
        }
        assert!(what(Some(&tag)).contains("gudang"));
        let reason = why(Some(&relate), RefusalReason::Unavailable);
        assert_eq!(reason, text("server.why_relation"));
    }

    #[test]
    fn a_full_list_says_how_much_fits() {
        let message = 9_u64.try_into().expect("an ID");
        let full = |command| why(Some(&command), RefusalReason::Full);
        let pins = full(Command::PinMessage { message });
        assert!(pins.contains(&limits::PINS.to_string()), "{pins}");
        let saved = full(Command::SaveMessage { message });
        assert!(saved.contains(&limits::SAVED.to_string()), "{saved}");
    }
}
