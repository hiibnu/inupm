//! The quick switcher and what it can do.

use gpui_kit::{
    App, AppContext, Context, Entity, SharedString, WeakEntity, Window, component::WindowExt,
};
use inupm_domain::{
    Capability, ConversationKind, Hit, MessageFilter, Permission, Presence, Workspace,
};
use inupm_settings::Section;
use inupm_tasks::{Scope, project_setup::Section as SetupSection};
use inupm_ui::{Appearance, Locale, Preferences, Setting};

use super::{Mode, Place, Shell, session::is_there};
use crate::{
    approvals::Origin,
    members::Side,
    remote,
    switcher::{self, Choice, Command, Switcher, SwitcherEvent},
};

impl Shell {
    /// The quick switcher, while it is open.
    pub fn switcher(&self) -> Option<Entity<Switcher>> {
        self.switcher.as_ref().and_then(WeakEntity::upgrade)
    }

    pub fn open_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let switcher = cx.new(|cx| {
            Switcher::new(
                self.workspace.clone(),
                self.recent(cx),
                self.commands(cx),
                self.more_commands(cx),
                window,
                cx,
            )
        });
        cx.subscribe_in(&switcher, window, |this, switcher, event, window, cx| {
            let words = switcher.read(cx).words(cx);
            // Closing first gives the keyboard back to where it was, which a
            // panel that opens next remembers.
            window.close_dialog(cx);
            match *event {
                SwitcherEvent::Chosen(choice) => this.follow_choice(choice, words, window, cx),
                SwitcherEvent::Beside(choice) => this.follow_beside(choice, words, window, cx),
                SwitcherEvent::Dismissed => {}
            }
        })
        .detach();
        self.switcher = Some(switcher.downgrade());
        switcher::open(switcher, window, cx);
    }

    /// Where the user was before, newest first.
    pub(super) fn recent(&self, cx: &App) -> Vec<Choice> {
        const RECENT: usize = 5;
        let data = self.workspace.read(cx);
        // The first one is on screen, except while the office covers it.
        let here = usize::from(self.mode == Mode::Work);
        let mut seen = Vec::new();
        let visited = self.visited.iter().enumerate();
        let visited = visited.filter(|(_, place)| self.is_open_to_me(**place, cx));
        let choices = visited.filter_map(|(ix, place)| {
            let choice = match *place {
                Place::Doc(id) => Choice::Go(Hit::Doc(data.doc(id)?.id)),
                Place::Task(id) => Choice::Go(Hit::Task(data.task(id)?.id)),
                Place::Inbox => Choice::Run(Command::Inbox),
                Place::Saved => Choice::Run(Command::Saved),
                Place::Drafts => Choice::Run(Command::Drafts),
                Place::Approvals => Choice::Run(Command::Approvals),
                Place::Goals => Choice::Run(Command::Goals),
                Place::Call | Place::ChatFiles(_) | Place::ChatDocs(_) => return None,
                Place::Automation => Choice::Run(Command::Rules),
                Place::Apps => Choice::Run(Command::Apps),
                Place::Members => Choice::Run(Command::Members),
                Place::Projects => Choice::Run(Command::Projects),
                Place::Attendance => Choice::Run(Command::Attendance),
                Place::Sales => Choice::Run(Command::Sales),
                Place::Threads => Choice::Run(Command::Threads),
                Place::Search => Choice::Run(Command::SearchMessages),
                Place::Channels => Choice::Run(Command::BrowseChannels),
                Place::Tasks(Scope::Mine) => Choice::Run(Command::MyTasks),
                Place::Tasks(Scope::Project(project))
                | Place::Files(project)
                | Place::Docs(project) => Choice::Go(Hit::Project(project)),
                Place::Tasks(Scope::Channel(id)) => Choice::Go(Hit::Channel(id)),
                Place::Conversation(id) => match data.conversation(id).map(|chat| chat.kind) {
                    Some(ConversationKind::Direct(member)) => Choice::Go(Hit::Member(member)),
                    Some(ConversationKind::Group) => Choice::Go(Hit::Group(id)),
                    _ => Choice::Go(Hit::Channel(id)),
                },
                Place::Settings => Choice::Run(Command::Settings(
                    self.settings
                        .as_ref()
                        .map_or_default(|settings| settings.read(cx).section()),
                )),
            };
            // Several places can lead to one page.
            let is_new = !seen.contains(&choice);
            seen.push(choice);
            (is_new && ix >= here).then_some(choice)
        });
        choices.take(RECENT).collect()
    }

    /// What can be done now. Leaves out settings that already apply.
    pub(super) fn commands(&self, cx: &App) -> Vec<Command> {
        let data = self.workspace.read(cx);
        let presence = data.member(data.me()).map(|me| me.presence);
        let mut commands = vec![Command::NewTask];
        if self.doc_home_here(cx).is_some() {
            commands.push(Command::NewDoc);
        }
        if let Some(project) = self.project_here(cx) {
            commands.extend(Self::project_commands(project, data));
        }
        commands.extend(self.call_commands(cx));
        if data.offers(Capability::DirectMessages) {
            commands.push(Command::NewChat);
        }
        if data.may(Permission::CreateChannels) {
            commands.push(Command::NewChannel);
        }
        if data.may(Permission::SeeOpenPlaces) {
            commands.push(Command::BrowseChannels);
        }
        let pages = [
            (Command::Inbox, Place::Inbox),
            (Command::Threads, Place::Threads),
            (Command::Saved, Place::Saved),
            (Command::Drafts, Place::Drafts),
            (Command::Approvals, Place::Approvals),
            (Command::AskApproval, Place::Approvals),
            (Command::Attendance, Place::Attendance),
            (Command::Sales, Place::Sales),
            (Command::MyTasks, Place::Tasks(Scope::Mine)),
            (Command::SearchMessages, Place::Search),
        ];
        let pages = pages.into_iter();
        let pages = pages.filter(|(_, place)| self.is_open_to_me(*place, cx));
        commands.extend(pages.map(|(command, _)| command));
        // Rare enough to leave the first rows to the places above.
        if data.may(Permission::SetUpProjects) {
            commands.push(Command::NewProject);
        }
        if self.is_open_to_me(Place::Goals, cx) {
            commands.extend([Command::Goals, Command::NewGoal]);
        }
        if self.is_open_to_me(Place::Projects, cx) {
            commands.push(Command::Projects);
        }
        if self.subject_here(cx).is_some() {
            commands.push(Command::NewWindow);
        }
        if !self.is_apart() {
            if data.offers(Capability::Office) {
                commands.push(match self.mode {
                    Mode::Work => Command::Office,
                    Mode::Office => Command::Work,
                });
            }
            commands.extend([Command::Sidebar, Command::UnreadOnly]);
        }
        if !self.is_apart() {
            commands.extend(Self::manage_commands(data, cx));
        }
        commands.push(Command::Quiet);
        let sections = Section::offered(data);
        commands.extend(sections.map(Command::Settings));
        commands.extend(
            Presence::OWN
                .into_iter()
                .filter(|option| Some(*option) != presence && data.offers(Capability::Presence))
                .map(Command::Status),
        );
        commands.extend(
            Appearance::ALL
                .iter()
                .copied()
                .filter(|option| *option != Preferences::get(cx).appearance)
                .map(Command::Appearance),
        );
        commands.extend(
            Locale::ALL
                .iter()
                .copied()
                .filter(|option| *option != self.locale)
                .map(Command::Language),
        );
        commands
    }

    /// What runs the workspace, and the way to another one.
    fn manage_commands(data: &Workspace, cx: &App) -> Vec<Command> {
        let mut commands = Vec::new();
        let pages = [
            (Command::Rules, Place::Automation),
            (Command::Apps, Place::Apps),
            (Command::Members, Place::Members),
        ];
        let pages = pages.into_iter();
        commands.extend(pages.filter(|it| is_there(it.1, data)).map(|it| it.0));
        if data.may(Permission::MakeRules) {
            commands.push(Command::NewRule);
        }
        if data.may(Permission::InvitePeople) {
            commands.push(Command::InvitePeople);
        }
        let others = remote::workspaces(data, cx)
            .into_iter()
            .filter(|it| !it.is_open);
        commands.extend(others.map(|it| Command::SwitchWorkspace(it.id)));
        if remote::can_create(data, cx) {
            commands.push(Command::NewWorkspace);
        }
        if data.can_rename() {
            commands.push(Command::RenameWorkspace);
        }
        if remote::current(cx).is_some() {
            commands.push(Command::PasteLink);
        }
        if Self::can_sign_out(data, cx) {
            commands.push(Command::SignOut);
        }
        commands
    }

    /// What can be done with the call that runs, or here.
    fn call_commands(&self, cx: &App) -> Vec<Command> {
        let data = self.workspace.read(cx);
        let here = match self.base(cx) {
            Place::Conversation(id) => Some(id),
            _ => None,
        };
        let mut commands = Vec::new();
        if data.my_call().is_some() {
            commands.extend([Command::OpenCall, Command::LeaveCall]);
        }
        let is_there = |id| data.my_call().is_some_and(|call| call.chat == Some(id));
        commands.extend(
            here.filter(|id| data.can_call(*id) && !is_there(*id))
                .map(Command::Call),
        );
        commands.extend(
            here.filter(|id| data.can_plan(*id))
                .map(Command::PlanMeeting),
        );
        commands
    }

    /// Opens a conversation beside the one on screen. Anything else opens as
    /// always.
    fn follow_beside(
        &mut self,
        choice: Choice,
        words: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = match choice {
            Choice::Go(Hit::Channel(id) | Hit::Group(id)) => Some(id),
            Choice::Go(Hit::Member(member)) => self.start_chat(&[member], cx),
            _ => None,
        };
        match chat {
            Some(id) => self.open_beside(id, window, cx),
            None => self.follow_choice(choice, words, window, cx),
        }
    }

    pub(super) fn follow_choice(
        &mut self,
        choice: Choice,
        words: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            Choice::Go(Hit::Channel(id) | Hit::Group(id)) => {
                self.open_conversation(id, window, cx);
            }
            Choice::Go(Hit::Member(member)) => self.write_to(member, window, cx),
            Choice::Go(Hit::Project(project)) => {
                self.open_tasks(Scope::Project(project), window, cx);
            }
            Choice::Go(Hit::Task(task)) => self.open_task(task, true, window, cx),
            Choice::Go(Hit::File(place, file)) => {
                self.open_found_file(place, file, window, cx);
            }
            Choice::Go(Hit::Doc(doc)) => self.open_doc(doc, window, cx),
            Choice::Read(path) => self.go_to_path(path, window, cx),
            Choice::AllMessages => {
                self.open_search(Some((words, MessageFilter::default())), window, cx);
            }
            Choice::Run(command) => self.run_command(command, window, cx),
        }
        self.is_animated = false;
    }

    pub(super) fn run_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::NewTask => {
                self.new_task_in(self.project_here(cx), window, cx);
            }
            Command::NewDoc => {
                if let Some(home) = self.doc_home_here(cx) {
                    self.new_doc(home, window, cx);
                }
            }
            Command::UseTemplate(id) => self.start_from_template(id, window, cx),
            Command::ProjectSettings(id) => {
                self.open_project_setup(id, SetupSection::default(), window, cx);
            }
            Command::NewChat => self.open_new_chat(window, cx),
            Command::NewChannel => self.open_new_channel(SharedString::default(), window, cx),
            Command::NewProject => self.open_new_project(window, cx),
            Command::BrowseChannels => self.open_channels(window, cx),
            Command::Projects => self.open_projects(window, cx),
            Command::Attendance => self.open_attendance(window, cx),
            Command::Sales => self.open_sales(window, cx),
            Command::Inbox => self.go(Place::Inbox, window, cx),
            Command::Threads => self.open_threads(window, cx),
            Command::Saved => self.open_saved(window, cx),
            Command::Drafts => self.open_drafts(window, cx),
            Command::Approvals => self.open_approvals(window, cx),
            Command::AskApproval => self.ask_approval(Origin::default(), window, cx),
            Command::Goals => self.open_goals(window, cx),
            Command::NewGoal => self.new_goal_here(window, cx),
            Command::MyTasks => self.open_tasks(Scope::Mine, window, cx),
            Command::SearchMessages => self.open_search(None, window, cx),
            Command::Office => self.set_mode(Mode::Office, false, window, cx),
            Command::Work => self.set_mode(Mode::Work, false, window, cx),
            Command::Sidebar => self.toggle_sidebar(window, cx),
            Command::UnreadOnly => self.toggle_unread_only(window, cx),
            Command::NewWindow => {
                if let Some(subject) = self.subject_here(cx) {
                    self.open_apart(subject, window, cx);
                }
            }
            Command::Settings(section) => self.open_settings(Some(section), window, cx),
            Command::Appearance(appearance) => {
                Preferences::change(cx, |preferences| preferences.appearance = appearance);
            }
            Command::Language(locale) => {
                Preferences::change(cx, |preferences| preferences.locale = locale);
            }
            Command::Quiet => self.toggle_quiet(cx),
            Command::Rules => self.open_rules(None, window, cx),
            Command::NewRule => self.new_rule(None, window, cx),
            Command::Apps => self.open_apps(window, cx),
            Command::Members => self.open_members(Side::People, window, cx),
            Command::InvitePeople => self.invite_people(window, cx),
            Command::SwitchWorkspace(id) => self.switch_workspace(id, window, cx),
            Command::NewWorkspace => self.open_new_workspace(window, cx),
            Command::RenameWorkspace => self.rename_workspace(window, cx),
            Command::PasteLink => self.open_paste_link(window, cx),
            Command::SignOut => self.sign_out(window, cx),
            Command::Call(chat) => self.call_in(chat, window, cx),
            Command::OpenCall => self.open_call(window, cx),
            Command::LeaveCall => self.leave_call(window, cx),
            Command::PlanMeeting(chat) => self.plan_meeting(chat, window, cx),
            Command::Status(presence) => self.workspace.update(cx, |workspace, cx| {
                workspace.set_my_presence(presence);
                cx.notify();
            }),
        }
    }
}
