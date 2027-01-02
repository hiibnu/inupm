//! What someone reads when the server did not take a change of theirs.

mod leave;
mod list;
mod rules;

use gpui_kit::{Context, Entity, SharedString, Window, component::WindowExt};
use inupm_domain::{
    ConversationId, DocHome, DocId, MessageId, MessagePath, Project, ProjectId, Scheduled,
    SendProblem, TaskId, Workspace,
    sync::{Refused, Unsent, UnsentPlace},
};
use inupm_protocol::{
    self as wire, ChannelField, Command, ProjectField, RefusalReason, TaskField, limits,
};
use inupm_ui::{notice, text, text_with};

pub(super) use list::Untaken;

use super::Shell;
use crate::remote::{self, Remote};

impl Shell {
    pub(super) fn tell_refused(
        &mut self,
        refused: &Refused,
        words: &[Unsent],
        remote: &Entity<Remote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut commands = refused.batches.iter().flat_map(|batch| &batch.commands);
        let first = commands.find(|it| {
            let is_mark = matches!(
                it,
                Command::MarkRead { .. }
                    | Command::MarkUnread { .. }
                    | Command::MarkThreadRead { .. }
            );
            !is_mark
        });
        // The undo of asking deletes the card first, but is about the request.
        let undone = matches!(first, Some(Command::DeleteMessage { .. }))
            .then(|| commands.find(|it| matches!(it, Command::DeleteApproval { .. })))
            .flatten();
        let reason = refused.reason;
        if reason == RefusalReason::Unavailable {
            match first {
                Some(Command::EditScheduled { message, .. }) => {
                    let sent = self.sent_from(*message, words, cx);
                    let is_back = remote.update(cx, |remote, cx| {
                        let back = words.iter().filter(|it| remote.go_on_with(it, cx));
                        back.count() == words.len()
                    });
                    if is_back {
                        let words = sent.map_or("later.waits_no_more", |_| "later.sent_before");
                        window.push_notification(notice(move || text(words)).autohide(false), cx);
                        return;
                    }
                }
                Some(Command::DeleteScheduled { message }) => {
                    if let Some(path) = self.sent_from(*message, words, cx) {
                        self.tell_sent_already(path, window, cx);
                        return;
                    }
                }
                _ => {}
            }
        }
        let is_own = first.is_some_and(|it| is_of_ones_own(it, self.workspace.read(cx)));
        let archived = (reason == RefusalReason::Unavailable)
            .then(|| archived_place(first, words, self.workspace.read(cx)))
            .flatten();
        let first = undone.or(first).cloned();
        let title = move || {
            let what = what(first.as_ref());
            let why = archived.map_or_else(|| why(first.as_ref(), reason, is_own), text);
            SharedString::from(format!("{what} {why}"))
        };
        if words.is_empty() {
            self.tell_not_done(title, window, cx);
        } else {
            self.tell_words(title, words.to_vec(), remote, window, cx);
        }
    }

    /// A document went away while somebody wrote in it.
    pub(super) fn tell_lost(
        &mut self,
        doc: DocId,
        words: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = || text("doc.words_left");
        let place = doc.on_wire().map(|doc| UnsentPlace::Doc { doc });
        let kept = remote::current(cx).zip(place).and_then(|(remote, place)| {
            let words = remote.update(cx, |it, cx| it.keep_unsent(place, words.to_string(), cx));
            Some((words?, remote))
        });
        match kept {
            Some((words, remote)) => self.tell_words(title, vec![words], &remote, window, cx),
            None => self.tell_left(title, words.to_string(), window, cx),
        }
    }

    /// Where a message is that waited until now, if it was sent.
    fn sent_from(
        &self,
        message: wire::MessageId,
        words: &[Unsent],
        cx: &gpui_kit::App,
    ) -> Option<MessagePath> {
        let data = self.workspace.read(cx);
        let id = MessageId::from(message);
        let place = words.first().and_then(|it| match it.place {
            UnsentPlace::Message { conversation } | UnsentPlace::Reply { conversation, .. } => {
                Some(ConversationId::from(conversation))
            }
            _ => None,
        });
        let chats = data.visible_conversations().map(|chat| chat.id);
        place
            .into_iter()
            .chain(chats)
            .find_map(|chat| data.locate(chat, id))
    }

    /// Says once what a server could not send at its time, and what it did not
    /// keep for the other devices.
    pub(super) fn tell_unsendable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_settled(window, cx);
        let unsendable = self.workspace.update(cx, |data, cx| {
            let unsendable = data.take_unsendable();
            if !unsendable.is_empty() {
                cx.notify();
            }
            unsendable
        });
        for Scheduled {
            id,
            text: words,
            problem,
            ..
        } in unsendable
        {
            let why = match problem {
                Some(SendProblem::Closed) => "later.why_closed",
                Some(SendProblem::Gone) | None => "later.why_gone",
            };
            let title = move || format!("{} {}", text("later.not_sent"), text(why)).into();
            self.tell_not_sent(title, words.to_string(), id, window, cx);
        }
        let data = self.workspace.read(cx);
        let refused = data.drafts().map(|draft| draft.place);
        let refused: Vec<_> = refused.filter(|it| data.is_draft_refused(*it)).collect();
        let is_new = refused.iter().any(|it| !self.live.kept_here.contains(it));
        self.live.kept_here = refused;
        if is_new {
            let words = notice(|| text("drafts.not_taken")).autohide(true);
            window.push_notification(words, cx);
        }
    }
}

/// What is said of the place it was for, if this device knows that the place was
/// put away. The server only says that it cannot be used.
fn archived_place(
    command: Option<&Command>,
    words: &[Unsent],
    data: &Workspace,
) -> Option<&'static str> {
    let of_chat = |id: wire::ConversationId| {
        let chat = data.conversation(ConversationId::from(id));
        chat.is_some_and(|it| it.is_archived)
            .then_some("channel.is_archived")
    };
    let of_project = |id: ProjectId| {
        let project = data.project(id);
        project
            .is_some_and(|it| it.is_archived)
            .then_some("project.is_archived")
    };
    let of_task = |id: TaskId| of_project(data.task(id)?.project);
    let of_doc = |id: wire::DocId| match data.doc(id.into())?.home {
        DocHome::Channel(chat) => {
            let chat = data.conversation(chat);
            chat.is_some_and(|it| it.is_archived)
                .then_some("channel.is_archived")
        }
        DocHome::Project(project) => of_project(project),
    };
    match words.first().map(|it| it.place) {
        Some(
            UnsentPlace::Message { conversation }
            | UnsentPlace::Reply { conversation, .. }
            | UnsentPlace::Purpose { conversation },
        ) => return of_chat(conversation),
        Some(UnsentPlace::NewTask { project }) => return of_project(project.into()),
        Some(
            UnsentPlace::Title { task }
            | UnsentPlace::Description { task }
            | UnsentPlace::Step { task }
            | UnsentPlace::Comment { task }
            | UnsentPlace::TaskFiles { task },
        ) => return of_task(task.into()),
        Some(UnsentPlace::Doc { doc } | UnsentPlace::DocComment { doc }) => return of_doc(doc),
        _ => {}
    }
    match command? {
        Command::CreateRule { .. }
        | Command::ChangeRule { .. }
        | Command::SwitchRule { .. }
        | Command::DeleteRule { .. }
        | Command::RestoreRule { .. } => rules::archived_place(command?, data),
        Command::ChangeTask { task, .. }
        | Command::PlaceTask { task, .. }
        | Command::DeleteTask { task }
        | Command::TagTask { task, .. }
        | Command::SetHelper { task, .. } => of_task(TaskId::from(*task)),
        Command::WriteDoc { doc, .. }
        | Command::DeleteDoc { doc, .. }
        | Command::RestoreDoc { doc } => of_doc(*doc),
        _ => None,
    }
}

/// Whether it needs room among what only this person has.
fn is_of_ones_own(command: &Command, data: &Workspace) -> bool {
    let in_project = |id: wire::ProjectId| {
        data.project(ProjectId::from(id))
            .is_some_and(Project::is_private)
    };
    let of_task = |id: wire::TaskId| {
        let task = data.task(TaskId::from(id));
        let project = task.and_then(|task| data.project(task.project));
        project.is_some_and(Project::is_private)
    };
    match command {
        Command::CreateTask(new) => in_project(new.project),
        Command::CreateTasks { tasks } => tasks.first().is_some_and(|it| in_project(it.project)),
        Command::MoveTask { to, .. } => in_project(*to),
        Command::ChangeTask { task, .. }
        | Command::RestoreTask { task }
        | Command::AddStep { task, .. } => of_task(*task),
        _ => false,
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
        Some(Command::SetHoliday { .. }) => "server.refused_holiday",
        Some(Command::SetLeaveQuota { .. }) => "server.refused_leave_quota",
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
        Command::SetProjectMember { .. } => "server.refused_project_members",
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
        command => return what_of_ones_own(command),
    })
}

/// The same for messages that wait, meetings and their rooms, approvals, teams, the sidebar,
/// saved views, documents, goals, and rules.
fn what_of_ones_own(command: &Command) -> SharedString {
    text(match command {
        Command::Schedule(_) => "server.refused_later",
        Command::SendScheduled { .. } => "server.refused_message",
        Command::EditScheduled { .. }
        | Command::MoveScheduled { .. }
        | Command::DeleteScheduled { .. }
        | Command::RestoreScheduled { .. } => "server.refused_later_change",
        Command::PlanMeeting(new) => {
            return text_with("server.refused_meeting", "title", &new.plan.title);
        }
        Command::ChangeMeeting { .. }
        | Command::CancelMeeting { .. }
        | Command::RestoreMeeting { .. } => "server.refused_meeting_change",
        Command::CreateRoom { name, .. } => return text_with("server.refused_room", "name", name),
        Command::RenameRoom { .. } | Command::DeleteRoom { .. } | Command::RestoreRoom { .. } => {
            "server.refused_room_change"
        }
        Command::AskApproval(new) => {
            return text_with("server.refused_approval", "title", &new.title);
        }
        Command::AnswerApproval { .. } | Command::TakeBackAnswer { .. } => "server.refused_answer",
        Command::WithdrawApproval { .. } | Command::DeleteApproval { .. } => {
            "server.refused_approval_change"
        }
        Command::CreateTeam(new) => return text_with("server.refused_team", "name", &new.name),
        Command::RenameTeam { .. }
        | Command::SetTeamMember { .. }
        | Command::DeleteTeam { .. }
        | Command::RestoreTeam { .. } => "server.refused_team_change",
        Command::CreateSection { name, .. } => {
            return text_with("server.refused_section", "name", name);
        }
        Command::RenameSection { .. }
        | Command::PlaceSection { .. }
        | Command::DeleteSection { .. }
        | Command::RestoreSection { .. }
        | Command::PutInSection { .. }
        | Command::SetStar { .. }
        | Command::OrderRows { .. }
        | Command::SortShelf { .. } => "server.refused_sidebar",
        Command::SaveView(new) => return text_with("server.refused_view", "name", &new.name),
        Command::RenameView { .. }
        | Command::ChangeView { .. }
        | Command::DeleteView { .. }
        | Command::RestoreView { .. } => "server.refused_view_change",
        Command::CreateDoc { .. } => "server.refused_doc",
        Command::WriteDoc { .. } => "server.refused_doc_change",
        Command::DeleteDoc { .. } | Command::RestoreDoc { .. } => "server.refused_doc_move",
        Command::CommentDoc { .. } | Command::AnswerDocComment { .. } => "server.refused_comment",
        Command::ResolveDocComment { .. }
        | Command::DeleteDocComment { .. }
        | Command::RestoreDocComment { .. } => "server.refused_doc_comment",
        Command::CreateGoal { title, .. } => {
            return text_with("server.refused_goal", "title", title);
        }
        Command::ChangeGoal { .. } => "server.refused_goal_change",
        Command::LinkGoalTask { .. } => "server.refused_goal_link",
        Command::DeleteGoal { .. } | Command::RestoreGoal { .. } => "server.refused_goal_move",
        Command::CheckInGoal { .. } => "server.refused_check_in",
        Command::DeleteCheckIn { .. } | Command::RestoreCheckIn { .. } => {
            "server.refused_check_in_move"
        }
        command => return rules::what(command).unwrap_or_else(|| text("server.refused_change")),
    })
}

/// Whether it adds to what all tasks together may hold.
fn needs_room(command: &Command) -> bool {
    matches!(
        command,
        Command::CreateTask(_)
            | Command::CreateTasks { .. }
            | Command::ChangeTask { .. }
            | Command::RestoreTask { .. }
            | Command::MoveTask { .. }
            | Command::AddStep { .. }
            | Command::ChangeStep { .. }
            | Command::RestoreStep { .. }
    )
}

/// Why there is no room for one more, where people are told how many fit.
fn why_no_more(command: &Command) -> Option<SharedString> {
    let (key, most) = match command {
        Command::PinMessage { .. } => ("server.why_pins", limits::PINS),
        Command::SaveMessage { .. } => ("server.why_saved", limits::SAVED),
        Command::PlanMeeting(_) | Command::RestoreMeeting { .. } => {
            ("server.why_meetings", limits::MEETINGS)
        }
        Command::CreateRoom { .. } | Command::RestoreRoom { .. } => {
            ("server.why_rooms", limits::MEETING_ROOMS)
        }
        Command::AskApproval(_) => ("server.why_approvals", limits::APPROVALS),
        Command::SaveTemplate(_) => ("server.why_templates", limits::TEMPLATES),
        Command::CreateSection { .. } | Command::RestoreSection { .. } => {
            ("server.why_sections", limits::SECTIONS)
        }
        Command::CreateDoc { .. } | Command::RestoreDoc { .. } => ("server.why_docs", limits::DOCS),
        Command::CommentDoc { .. } | Command::RestoreDocComment { .. } => {
            ("server.why_doc_comments", limits::DOC_COMMENTS)
        }
        Command::AnswerDocComment { .. } => ("server.why_doc_answers", limits::DOC_ANSWERS),
        Command::WriteDoc { .. } => return Some(text("server.why_doc_room")),
        Command::CreateGoal { .. } | Command::RestoreGoal { .. } => {
            ("server.why_goals", limits::GOALS)
        }
        Command::ChangeGoal { .. } => ("server.why_goal_results", limits::GOAL_RESULTS),
        Command::LinkGoalTask { .. } => ("server.why_goal_tasks", limits::GOAL_TASKS),
        Command::CheckInGoal { .. } | Command::RestoreCheckIn { .. } => {
            ("server.why_check_ins", limits::CHECK_INS)
        }
        command => return rules::why_no_more(command),
    };
    Some(text_with(key, "count", &most.to_string()))
}

/// `is_own` says that it is about something that only this person has.
fn why(command: Option<&Command>, reason: RefusalReason, is_own: bool) -> SharedString {
    if let Some(words) = command.and_then(|it| leave::why(it, reason)) {
        return words;
    }
    let full = command.filter(|_| reason == RefusalReason::Full);
    if let Some(words) = full.and_then(why_no_more) {
        return words;
    }
    let gone = command.filter(|_| reason == RefusalReason::Unavailable);
    if let Some(words) = gone.and_then(rules::why_not) {
        return words;
    }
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
        (
            RefusalReason::Unavailable,
            Some(
                Command::ChangeMeeting { .. }
                | Command::CancelMeeting { .. }
                | Command::RestoreMeeting { .. },
            ),
        ) => "server.why_meeting",
        (RefusalReason::Unavailable, Some(Command::AskApproval(_))) => "server.why_ask",
        (
            RefusalReason::Unavailable,
            Some(
                Command::AnswerApproval { .. }
                | Command::TakeBackAnswer { .. }
                | Command::WithdrawApproval { .. }
                | Command::DeleteApproval { .. },
            ),
        ) => "server.why_approval",
        (
            RefusalReason::Unavailable,
            Some(
                Command::CreateGoal { .. }
                | Command::ChangeGoal { .. }
                | Command::LinkGoalTask { .. },
            ),
        ) => "server.why_goal_parts",
        (
            RefusalReason::Unavailable,
            Some(
                Command::DeleteGoal { .. }
                | Command::RestoreGoal { .. }
                | Command::CheckInGoal { .. }
                | Command::DeleteCheckIn { .. }
                | Command::RestoreCheckIn { .. },
            ),
        ) => "server.why_goal",
        (RefusalReason::Unavailable, _) => "server.why_unavailable",
        // The form checked the rest. Only the time goes on while a plan waits.
        (RefusalReason::Invalid, Some(Command::PlanMeeting(_) | Command::ChangeMeeting { .. })) => {
            "server.why_meeting_over"
        }
        (RefusalReason::Invalid, _) => "server.why_invalid",
        (RefusalReason::Taken, Some(Command::PlanMeeting(_) | Command::ChangeMeeting { .. })) => {
            "server.why_room_taken"
        }
        (RefusalReason::Taken, _) => "server.why_taken",
        (
            RefusalReason::Full,
            Some(
                Command::Schedule(_)
                | Command::EditScheduled { .. }
                | Command::RestoreScheduled { .. }
                | Command::SaveView(_)
                | Command::RenameView { .. }
                | Command::ChangeView { .. }
                | Command::RestoreView { .. },
            ),
        ) => "server.why_own_full",
        (RefusalReason::Full, Some(command)) if needs_room(command) => {
            if is_own {
                "server.why_own_tasks_full"
            } else {
                "server.why_tasks_full"
            }
        }
        (RefusalReason::Full, _) => "server.why_full",
        (RefusalReason::Unsupported | RefusalReason::Unknown, _) => "server.why_unsupported",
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
            let reason = why(Some(&command), RefusalReason::Taken, false);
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
        let reason = why(Some(&relate), RefusalReason::Unavailable, false);
        assert_eq!(reason, text("server.why_relation"));
    }

    #[test]
    fn a_full_list_says_how_much_fits() {
        let message = 9_u64.try_into().expect("an ID");
        let full = |command| why(Some(&command), RefusalReason::Full, false);
        let pins = full(Command::PinMessage { message });
        assert!(pins.contains(&limits::PINS.to_string()), "{pins}");
        let saved = full(Command::SaveMessage { message });
        assert!(saved.contains(&limits::SAVED.to_string()), "{saved}");
    }

    #[test]
    fn a_full_workspace_says_whose_room_is_meant() {
        let step = Command::RestoreTask {
            task: 8_u64.try_into().expect("an ID"),
        };
        let shared = why(Some(&step), RefusalReason::Full, false);
        assert_eq!(shared, text("server.why_tasks_full"));
        let own = why(Some(&step), RefusalReason::Full, true);
        assert_eq!(own, text("server.why_own_tasks_full"));
        let waiting = Command::EditScheduled {
            message: 9_u64.try_into().expect("an ID"),
            body: "Halo".into(),
        };
        let own = why(Some(&waiting), RefusalReason::Full, false);
        assert_eq!(own, text("server.why_own_full"));
        for words in [shared, own] {
            assert!(!words.starts_with("server."), "{words}");
        }
    }

    #[test]
    fn a_refused_meeting_says_which_and_why() {
        let meeting = 9_u64.try_into().expect("an ID");
        let plan = inupm_protocol::MeetingPlan {
            title: "Cek rak".into(),
            at: inupm_protocol::Timestamp::from_unix_millis(1),
            minutes: 30,
            people: Vec::new(),
            note: String::new(),
            room: None,
        };
        let new = Command::PlanMeeting(inupm_protocol::NewMeeting {
            id: meeting,
            conversation: ConversationId::new(7).expect("an ID"),
            plan: plan.clone(),
        });
        assert!(what(Some(&new)).contains("Cek rak"));
        let full = why(Some(&new), RefusalReason::Full, false);
        assert!(full.contains(&limits::MEETINGS.to_string()), "{full}");
        let taken = why(Some(&new), RefusalReason::Taken, false);
        assert_eq!(taken, text("server.why_room_taken"));
        let change = Command::ChangeMeeting { meeting, plan };
        for command in [&new, &change] {
            let over = why(Some(command), RefusalReason::Invalid, false);
            assert_eq!(over, text("server.why_meeting_over"));
            assert!(!over.starts_with("server."), "{over}");
        }
        for command in [
            change,
            Command::CancelMeeting { meeting },
            Command::RestoreMeeting { meeting },
        ] {
            assert_eq!(what(Some(&command)), text("server.refused_meeting_change"));
            let gone = why(Some(&command), RefusalReason::Unavailable, false);
            assert_eq!(gone, text("server.why_meeting"));
        }
    }

    #[test]
    fn a_refused_request_says_which_and_why() {
        let approval = 9_u64.try_into().expect("an ID");
        let ask = Command::AskApproval(wire::NewApproval {
            id: approval,
            what: wire::ApprovalKind::Other,
            title: "Akses gudang".into(),
            note: String::new(),
            files: Vec::new(),
            approvers: Vec::new(),
            is_in_order: false,
            task: None,
            card: None,
        });
        assert!(what(Some(&ask)).contains("Akses gudang"));
        let gone = why(Some(&ask), RefusalReason::Unavailable, false);
        assert_eq!(gone, text("server.why_ask"));
        let full = why(Some(&ask), RefusalReason::Full, false);
        assert!(full.contains(&limits::APPROVALS.to_string()), "{full}");
        for command in [
            Command::AnswerApproval {
                approval,
                is_yes: true,
                reason: String::new(),
            },
            Command::TakeBackAnswer { approval },
            Command::WithdrawApproval {
                approval,
                is_withdrawn: true,
            },
            Command::DeleteApproval { approval },
        ] {
            assert_ne!(what(Some(&command)), text("server.refused_change"));
            let gone = why(Some(&command), RefusalReason::Unavailable, false);
            assert_eq!(gone, text("server.why_approval"));
        }
    }

    #[test]
    fn a_refused_document_says_what_and_why() {
        let doc = 9_u64.try_into().expect("an ID");
        let comment = 8_u64.try_into().expect("an ID");
        let words = wire::DocText::default;
        let write = Command::WriteDoc {
            doc,
            from: words(),
            to: words(),
            guessed: Vec::new(),
            restores: None,
        };
        let create = Command::CreateDoc {
            id: doc,
            home: wire::DocHome::Project {
                project: 5_u64.try_into().expect("an ID"),
            },
            text: words(),
        };
        let say = Command::CommentDoc {
            id: comment,
            doc,
            passage: None,
            body: "Halo".into(),
        };
        let answer = Command::AnswerDocComment {
            comment,
            body: "Halo".into(),
        };
        for (command, most) in [
            (create, limits::DOCS),
            (Command::RestoreDoc { doc }, limits::DOCS),
            (say, limits::DOC_COMMENTS),
            (Command::RestoreDocComment { comment }, limits::DOC_COMMENTS),
            (answer, limits::DOC_ANSWERS),
        ] {
            assert_ne!(what(Some(&command)), text("server.refused_change"));
            let full = why(Some(&command), RefusalReason::Full, false);
            assert!(full.contains(&most.to_string()), "{full}");
        }
        assert_eq!(what(Some(&write)), text("server.refused_doc_change"));
        let full = why(Some(&write), RefusalReason::Full, false);
        assert_eq!(full, text("server.why_doc_room"));
        assert!(!full.starts_with("server."), "{full}");
    }

    #[test]
    fn a_refused_goal_says_what_and_why() {
        let goal = 9_u64.try_into().expect("an ID");
        let check_in = 8_u64.try_into().expect("an ID");
        let member = 2_u64.try_into().expect("an ID");
        let task = 7_u64.try_into().expect("an ID");
        let quarter = wire::Quarter {
            year: 2027,
            number: 1,
        };
        let create = Command::CreateGoal {
            id: goal,
            title: "Semua toko".into(),
            owner: member,
            quarter,
            results: Vec::new(),
            projects: Vec::new(),
        };
        let change = Command::ChangeGoal {
            goal,
            change: wire::GoalChange::default(),
        };
        let link = Command::LinkGoalTask {
            goal,
            task,
            is_linked: true,
        };
        let say = Command::CheckInGoal {
            id: check_in,
            goal,
            status: wire::GoalStatus::Behind,
            note: String::new(),
            values: Vec::new(),
        };
        assert!(what(Some(&create)).contains("Semua toko"));
        for (command, most) in [
            (create, limits::GOALS),
            (Command::RestoreGoal { goal }, limits::GOALS),
            (change, limits::GOAL_RESULTS),
            (link, limits::GOAL_TASKS),
            (say, limits::CHECK_INS),
            (Command::RestoreCheckIn { check_in }, limits::CHECK_INS),
        ] {
            assert_ne!(what(Some(&command)), text("server.refused_change"));
            let full = why(Some(&command), RefusalReason::Full, false);
            assert!(full.contains(&most.to_string()), "{full}");
            let gone = why(Some(&command), RefusalReason::Unavailable, false);
            assert!(gone.to_lowercase().contains("target"), "{gone}");
        }
        for command in [
            Command::DeleteGoal { goal },
            Command::DeleteCheckIn { check_in },
        ] {
            assert_ne!(what(Some(&command)), text("server.refused_change"));
            let gone = why(Some(&command), RefusalReason::Unavailable, false);
            assert_eq!(gone, text("server.why_goal"));
        }
    }

    #[test]
    fn what_is_ones_own_has_words_of_its_own() {
        let message = 9_u64.try_into().expect("an ID");
        let section = 5_u64.try_into().expect("an ID");
        let team = 6_u64.try_into().expect("an ID");
        let view = 7_u64.try_into().expect("an ID");
        let name = "gudang".to_owned();
        for command in [
            Command::MoveScheduled {
                message,
                at: inupm_protocol::Timestamp::from_unix_millis(1),
            },
            Command::DeleteTeam { team },
            Command::DeleteSection { section },
            Command::DeleteView { view },
            Command::CreateSection { id: section, name },
        ] {
            let words = what(Some(&command));
            assert!(!words.starts_with("server."), "{words}");
            assert_ne!(words, text("server.refused_change"));
        }
    }
}
