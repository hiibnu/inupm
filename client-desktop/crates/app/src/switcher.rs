//! The quick switcher: one field that finds places, people, tasks, and
//! commands.

use std::cmp::Reverse;

use gpui_kit::{
    Action, AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt, Window,
    assets::IconName as AppIcon,
    canvas,
    component::{
        ActiveTheme, Icon, IndexPath, Sizable, WindowExt,
        command::{Command as Palette, CommandGroup, CommandItem, CommandState},
        h_flex,
        kbd::Kbd,
        live_region::LiveRegion,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::OpenCall;
use inupm_domain::{
    Capability, ConversationId, FileScope, Finder, Hit, LooksAt, MessageFilter, MessagePath,
    Presence, ProjectId, Query, Reach, Score, TaskStatus, TemplateId, Workspace, WorkspaceId,
};
use inupm_settings::Section;
use inupm_ui::{
    Actor, Appearance, IconTile, Locale, PersonToken, Setting, StatusGlyph, TokenSize, TypeScale,
    app_tokens, conversation_tile, doc_home_label, doc_title,
    files::{FileThumb, file_place_label},
    found_text, member_count, message_words, presence_label, task_status_label, text, text_with,
};

use crate::{
    BrowseChannels, NewChat, OpenBeside, OpenThreads, SearchMessages, ToggleOffice, ToggleQuiet,
    ToggleSidebar, ToggleSwitcher, ToggleUnreadOnly, calls::LeaveCall, remote,
};

pub const CONTEXT: &str = "Switcher";
/// More of one kind than this means the query says too little.
const LIMIT: usize = 12;
/// Messages are for a glance here. The search page has all of them.
const MESSAGES: usize = 3;
/// The box in front of every row.
const LEADING: f32 = 1.75;

/// Something the application can do from anywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    NewTask,
    NewDoc,
    UseTemplate(TemplateId),
    ProjectSettings(ProjectId),
    NewChat,
    NewChannel,
    NewProject,
    Projects,
    BrowseChannels,
    Inbox,
    Threads,
    Saved,
    Drafts,
    Approvals,
    AskApproval,
    Attendance,
    Sales,
    Goals,
    NewGoal,
    MyTasks,
    SearchMessages,
    Office,
    Work,
    Sidebar,
    UnreadOnly,
    NewWindow,
    Settings(Section),
    Appearance(Appearance),
    Language(Locale),
    Status(Presence),
    /// Asks to be left alone, or ends that.
    Quiet,
    /// Calls in the conversation on screen, or joins the call there.
    Call(ConversationId),
    OpenCall,
    LeaveCall,
    PlanMeeting(ConversationId),
    Rules,
    NewRule,
    Apps,
    Members,
    InvitePeople,
    SwitchWorkspace(WorkspaceId),
    NewWorkspace,
    /// Only on a server.
    RenameWorkspace,
    PasteLink,
    SignOut,
}

impl Command {
    fn label(self, data: &Workspace, cx: &App) -> SharedString {
        match self {
            Self::UseTemplate(id) => {
                let name = data.template(id).map_or("", |template| &template.name);
                text_with("switcher.use_template", "name", name)
            }
            Self::ProjectSettings(id) => {
                let name = data.project(id).map_or("", |project| &project.name);
                text_with("switcher.project_settings", "name", name)
            }
            Self::NewTask => text("switcher.new_task"),
            Self::NewDoc => text("doc.new"),
            Self::NewChat => text("channel.new_chat"),
            Self::NewChannel => text("channel.create"),
            Self::NewProject => text("project.create"),
            Self::Projects => text("project.all"),
            Self::BrowseChannels => text("channel.browse"),
            Self::Inbox => text("nav.inbox"),
            Self::Threads => text("thread.title"),
            Self::Saved => text("nav.saved"),
            Self::Drafts => text("nav.drafts"),
            Self::Approvals => text("approval.title"),
            Self::AskApproval => text("approval.ask"),
            Self::Attendance => text("attendance.title"),
            Self::Sales => text("sales.title"),
            Self::Goals => text("goal.title"),
            Self::NewGoal => text("goal.new_more"),
            Self::Rules => text("rule.page"),
            Self::NewRule => text("rule.new_more"),
            Self::Apps => text("app.page"),
            Self::Members => text("member.page"),
            Self::InvitePeople => text("member.invite_menu"),
            Self::SwitchWorkspace(id) => {
                let all = remote::workspaces(data, cx);
                let name = all.iter().find(|it| it.id == id).map_or("", |it| &it.name);
                text_with("workspace.switch_to", "name", name)
            }
            Self::NewWorkspace => text("workspace.new"),
            Self::RenameWorkspace => text("workspace.rename"),
            Self::PasteLink => text("workspace.paste_link"),
            Self::SignOut => text("workspace.sign_out"),
            Self::MyTasks => text("nav.my_tasks"),
            Self::SearchMessages => text("search.open"),
            Self::Office => text("switcher.to_office"),
            Self::Work => text("switcher.to_work"),
            Self::Sidebar => text("nav.toggle_sidebar"),
            Self::UnreadOnly => text("switcher.unread_only"),
            Self::NewWindow => text("window.new"),
            Self::Settings(section) => text_with("switcher.settings", "name", &section.title()),
            Self::Appearance(appearance) => {
                text_with("switcher.appearance", "name", &appearance.label())
            }
            Self::Language(locale) => text_with("switcher.language", "name", &locale.label()),
            Self::Status(presence) => {
                text_with("switcher.status", "name", &presence_label(presence))
            }
            Self::Quiet if data.quiet_until(data.me()).is_some() => text("quiet.end"),
            Self::Quiet => text("quiet.start_hour"),
            Self::Call(_) => text("switcher.call"),
            Self::OpenCall => text("call.open"),
            Self::LeaveCall => text("switcher.leave_call"),
            Self::PlanMeeting(_) => text("meeting.plan"),
        }
    }

    /// What else people call it.
    fn other_name(self) -> Option<SharedString> {
        match self {
            Self::NewChannel => Some(text("channel.new_title")),
            Self::NewProject => Some(text("project.new_title")),
            Self::Office => Some(text("nav.office")),
            Self::Work => Some(text("nav.work")),
            _ => None,
        }
    }

    /// How well the typed words fit one of its names.
    fn score(self, query: &Query, data: &Workspace, cx: &App) -> Option<Score> {
        let other = self.other_name().and_then(|name| query.score(&name));
        query.score(&self.label(data, cx)).max(other)
    }

    /// Which project it is about, where its name does not say so.
    fn detail(self, data: &Workspace) -> Option<SharedString> {
        let Self::UseTemplate(id) = self else {
            return None;
        };
        let project = data.project(data.template(id)?.project)?;
        Some((&project.name).into())
    }

    fn icon(self) -> AppIcon {
        match self {
            Self::NewTask => AppIcon::Plus,
            Self::NewDoc => AppIcon::NotebookText,
            Self::UseTemplate(_) => AppIcon::LayoutTemplate,
            Self::ProjectSettings(_) => AppIcon::Settings2,
            Self::NewChat => AppIcon::SquarePen,
            Self::NewChannel => AppIcon::Hash,
            Self::NewProject | Self::Projects => AppIcon::FolderKanban,
            Self::BrowseChannels => AppIcon::Compass,
            Self::Inbox => AppIcon::Inbox,
            Self::Threads => AppIcon::MessageCircle,
            Self::Saved => AppIcon::Bookmark,
            Self::Drafts | Self::RenameWorkspace => AppIcon::Pencil,
            Self::Approvals | Self::AskApproval => AppIcon::Stamp,
            Self::Attendance => AppIcon::Clock,
            Self::Sales => AppIcon::TrendingUp,
            Self::Goals | Self::NewGoal => AppIcon::Target,
            Self::MyTasks => AppIcon::ListTodo,
            Self::SearchMessages => AppIcon::Search,
            Self::Work => AppIcon::MessagesSquare,
            Self::Sidebar => AppIcon::PanelLeft,
            Self::UnreadOnly => AppIcon::ListFilter,
            Self::NewWindow => AppIcon::AppWindow,
            Self::Settings(_) => AppIcon::SlidersHorizontal,
            Self::Appearance(_) => AppIcon::SunMoon,
            Self::Language(_) => AppIcon::Languages,
            Self::Status(_) => AppIcon::UserRound,
            Self::Quiet => AppIcon::Moon,
            Self::Call(_) | Self::OpenCall => AppIcon::Phone,
            Self::LeaveCall => AppIcon::PhoneOff,
            Self::PlanMeeting(_) => AppIcon::CalendarPlus,
            Self::Rules | Self::NewRule => AppIcon::Workflow,
            Self::Apps => AppIcon::Blocks,
            Self::Members => AppIcon::UsersRound,
            Self::InvitePeople => AppIcon::UserPlus,
            Self::Office | Self::SwitchWorkspace(_) | Self::NewWorkspace => AppIcon::Building2,
            Self::PasteLink => AppIcon::Link2,
            Self::SignOut => AppIcon::LogOut,
        }
    }

    fn shortcut(self) -> Option<Box<dyn Action>> {
        match self {
            Self::Office | Self::Work => Some(Box::new(ToggleOffice)),
            Self::Sidebar => Some(Box::new(ToggleSidebar)),
            Self::UnreadOnly => Some(Box::new(ToggleUnreadOnly)),
            Self::SearchMessages => Some(Box::new(SearchMessages)),
            Self::NewChat => Some(Box::new(NewChat)),
            Self::BrowseChannels => Some(Box::new(BrowseChannels)),
            Self::Threads => Some(Box::new(OpenThreads)),
            Self::Quiet => Some(Box::new(ToggleQuiet)),
            Self::OpenCall => Some(Box::new(OpenCall)),
            Self::LeaveCall => Some(Box::new(LeaveCall)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Go(Hit),
    /// Go to a message or a reply.
    Read(MessagePath),
    /// Show every message that fits what was typed.
    AllMessages,
    Run(Command),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitcherEvent {
    Chosen(Choice),
    /// Like chosen, but next to the conversation on screen.
    Beside(Choice),
    Dismissed,
}

struct Group {
    heading: &'static str,
    choices: Vec<Choice>,
}

/// Lives as long as it is open.
pub struct Switcher {
    workspace: Entity<Workspace>,
    finder: Finder,
    palette: Entity<CommandState>,
    /// Where the user was before, newest first.
    recent: Vec<Choice>,
    commands: Vec<Command>,
    /// Commands that only appear once someone types their name.
    more: Vec<Command>,
    groups: Vec<Group>,
    query: Query,
    /// How many messages fit.
    message_count: usize,
    /// How far a server is with looking for them.
    reach: Reach,
    looked_at: LooksAt,
    /// What was selected before the data changed. The palette only knows row
    /// positions, so it has to be told where the choice went.
    reselect: Option<Choice>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<SwitcherEvent> for Switcher {}

impl Focusable for Switcher {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.palette.focus_handle(cx)
    }
}

impl Switcher {
    pub fn new(
        workspace: Entity<Workspace>,
        recent: Vec<Choice>,
        commands: Vec<Command>,
        more: Vec<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            finder: Finder(cx.entity_id().as_u64()),
            palette: cx.new(|cx| CommandState::new(window, cx)),
            _subscriptions: [
                cx.observe(&workspace, |this, _, cx| {
                    this.reselect = this.reselect.or_else(|| this.selected(cx));
                    let now = this.workspace.read(cx).looks_at();
                    if now != this.looked_at {
                        this.looked_at = now;
                        if now == LooksAt::Server {
                            this.ask(cx);
                        }
                    }
                    this.refresh(cx);
                }),
                cx.on_release(|this, cx| {
                    this.workspace
                        .update(cx, |data, _| data.stop_looking(this.finder));
                }),
            ],
            workspace,
            recent,
            commands,
            more,
            groups: Vec::new(),
            query: Query::default(),
            message_count: 0,
            reach: Reach::Whole,
            looked_at: LooksAt::Everything,
            reselect: None,
        };
        this.refresh(cx);
        this
    }

    /// Every row in display order.
    pub fn choices(&self) -> impl Iterator<Item = Choice> + '_ {
        self.groups
            .iter()
            .flat_map(|group| group.choices.iter().copied())
    }

    pub fn selected(&self, cx: &App) -> Option<Choice> {
        self.choice_at(self.palette.read(cx).selected_index()?)
    }

    /// What was typed.
    pub fn words(&self, cx: &App) -> SharedString {
        self.palette.read(cx).query(cx)
    }

    #[cfg(feature = "perf")]
    pub(crate) fn palette(&self) -> Entity<CommandState> {
        self.palette.clone()
    }

    fn choice_at(&self, path: IndexPath) -> Option<Choice> {
        let group = self.groups.get(path.section)?;
        group.choices.get(path.row).copied()
    }

    /// Selects the remembered choice in its new row, or the first row if it is
    /// gone. The palette must have the new rows already.
    fn restore_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self.reselect.take() else {
            return;
        };
        let path = self.groups.iter().enumerate().find_map(|(section, group)| {
            let row = group.choices.iter().position(|item| *item == choice)?;
            Some(IndexPath::new(row).section(section))
        });
        self.palette.update(cx, |palette, cx| {
            palette.set_selected_index(Some(path.unwrap_or_default()), window, cx);
        });
    }

    /// Restores the selection after the frame that gives the palette its rows.
    fn watch_rows(cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        canvas(
            move |_, window, _| {
                window.on_next_frame(move |window, cx| {
                    // An error means the switcher closed.
                    _ = view.update(cx, |view, cx| view.restore_selection(window, cx));
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0()
    }

    /// Asks a server, if the workspace is on one that can answer.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let (words, finder) = (self.words(cx), self.finder);
        self.looked_at = self.workspace.update(cx, |data, cx| {
            let all = MessageFilter::default();
            let is_new = if words.trim().is_empty() {
                data.stop_looking(finder)
            } else {
                let is_new = data.look_for_messages(finder, &words, all, false);
                let place = FileScope::Everywhere;
                data.offers(Capability::Files)
                    && data.look_for_files(finder, &words, place, None, all)
                    || is_new
            };
            if is_new {
                cx.notify();
            }
            data.looks_at()
        });
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.query = Query::new(&self.words(cx));
        self.groups = if self.query.is_empty() {
            self.suggestions()
        } else {
            let mut groups = self.results(&self.query, cx);
            groups.extend(self.messages(cx));
            groups.extend(self.more_files(&groups, cx));
            groups
        };
        cx.notify();
    }

    fn suggestions(&self) -> Vec<Group> {
        let commands = self.commands.iter().map(|command| Choice::Run(*command));
        let groups = [
            Group {
                heading: "switcher.recent",
                choices: self.recent.clone(),
            },
            Group {
                heading: "switcher.commands",
                choices: commands
                    .filter(|choice| !self.recent.contains(choice))
                    .collect(),
            },
        ];
        groups
            .into_iter()
            .filter(|group| !group.choices.is_empty())
            .collect()
    }

    /// Results by kind. The kind with the best result comes first, so the
    /// first row is always the best one.
    fn results(&self, query: &Query, cx: &App) -> Vec<Group> {
        const HEADINGS: [&str; 7] = [
            "nav.channels",
            "switcher.people",
            "nav.projects",
            "nav.tasks",
            "doc.title",
            "files.title",
            "switcher.commands",
        ];
        let mut kinds: [Vec<(Choice, Score)>; 7] = Default::default();
        let data = self.workspace.read(cx);
        for (hit, score) in data.search(query, LIMIT) {
            let kind = match hit {
                Hit::Channel(_) => 0,
                Hit::Member(_) | Hit::Group(_) => 1,
                Hit::Project(_) => 2,
                Hit::Task(_) => 3,
                Hit::Doc(_) => 4,
                Hit::File(..) => 5,
            };
            kinds[kind].push((Choice::Go(hit), score));
        }
        // People and groups were each sorted on their own.
        kinds[1].sort_by_key(|(_, score)| Reverse(*score));
        kinds[6] = self
            .commands
            .iter()
            .chain(&self.more)
            .filter_map(|command| {
                let score = command.score(query, data, cx)?;
                Some((Choice::Run(*command), score))
            })
            .collect();
        kinds[6].sort_by_key(|(_, score)| Reverse(*score));

        let mut kinds: Vec<_> = HEADINGS
            .into_iter()
            .zip(kinds)
            .filter(|(_, rows)| !rows.is_empty())
            .collect();
        kinds.sort_by_key(|(_, rows)| Reverse(rows.first().map(|(_, score)| *score)));
        kinds
            .into_iter()
            .map(|(heading, rows)| Group {
                heading,
                choices: rows.into_iter().map(|(choice, _)| choice).collect(),
            })
            .collect()
    }

    /// The newest messages that fit, after everything with a name.
    fn messages(&mut self, cx: &App) -> Option<Group> {
        let data = self.workspace.read(cx);
        let everywhere = MessageFilter::default();
        let (here, here_count) = data.newest_messages(&self.query, everywhere, MESSAGES);
        let found = data.with_found_messages(self.finder, here);
        self.reach = found.reach;
        // Until a server answers only those on this computer are counted.
        let count = match (found.reach, data.found_messages(self.finder)) {
            (Reach::Whole, Some(_)) => found.count,
            _ => here_count,
        };
        let mut found = found.rows;
        found.truncate(MESSAGES);
        self.message_count = count;
        let mut choices: Vec<_> = found.into_iter().map(Choice::Read).collect();
        if count > MESSAGES {
            choices.push(Choice::AllMessages);
        }
        (!choices.is_empty()).then_some(Group {
            heading: "switcher.messages",
            choices,
        })
    }

    /// Files that only a server found. They stand at the end, so that no row
    /// above them moves when they come.
    fn more_files(&self, groups: &[Group], cx: &App) -> Option<Group> {
        let data = self.workspace.read(cx);
        let found = data.with_found_files(self.finder, Vec::new());
        let known: Vec<_> = groups.iter().flat_map(|it| &it.choices).collect();
        let found = found.rows.iter();
        let found = found.map(|it| Choice::Go(Hit::File(it.place, it.file.id)));
        let choices: Vec<_> = found
            .filter(|it| !known.contains(&it))
            .take(MESSAGES)
            .collect();
        (!choices.is_empty()).then_some(Group {
            heading: "switcher.more_files",
            choices,
        })
    }

    fn item(&self, choice: Choice, window: &Window, cx: &App) -> Option<CommandItem> {
        let row = self.row(choice, window, cx)?;
        let name = [Some(row.label.clone()), row.detail.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ");
        let workspace = self.workspace.clone();
        Some(
            CommandItem::new()
                .label(name)
                .child(move |_, cx| row.render(&workspace, cx)),
        )
    }
}

/// What one line says. The picture in front is built when it is drawn.
struct Row {
    choice: Choice,
    label: SharedString,
    detail: Option<SharedString>,
    shortcut: Option<Kbd>,
    /// Words to mark in the label.
    words: Option<Query>,
}

impl Switcher {
    fn row(&self, choice: Choice, window: &Window, cx: &App) -> Option<Row> {
        let data = self.workspace.read(cx);
        let mut shortcut = None;
        let mut words = None;
        let (label, detail) = match choice {
            Choice::Go(Hit::Channel(id)) => {
                let chat = data.conversation(id)?;
                let detail = (!data.is_in(chat)).then(|| text("channel.new"));
                ((&chat.name).into(), detail)
            }
            Choice::Go(Hit::Group(id)) => {
                let chat = data.conversation(id)?;
                ((&chat.name).into(), Some(member_count(chat)))
            }
            Choice::Go(Hit::Member(id)) => {
                let member = data.member(id)?;
                let known = data.presence_of(id);
                let known = known.filter(|_| data.offers(Capability::Presence));
                let detail = match known {
                    Some(presence) => format!("{} · {}", member.role, presence_label(presence)),
                    None => member.role.to_string(),
                };
                ((&member.name).into(), Some(detail.into()))
            }
            Choice::Go(Hit::Project(id)) => ((&data.project(id)?.name).into(), None),
            Choice::Go(Hit::Task(id)) => {
                let task = data.task(id)?;
                let detail = format!("{} · {}", task.key, task_status_label(task, data));
                ((&task.title).into(), Some(detail.into()))
            }
            Choice::Go(Hit::Doc(id)) => {
                let doc = data.doc(id)?;
                (doc_title(doc.title()), Some(doc_home_label(doc.home, data)))
            }
            Choice::Go(Hit::File(place, id)) => {
                let file = data.file_at(place, id)?;
                ((&file.name).into(), Some(file_place_label(place, data)))
            }
            Choice::Read(path) => {
                let message = data.known_message(path)?;
                let author = Actor::of(message.author, data)?;
                words = Some(self.query.clone());
                let detail = format!(
                    "{} · {}",
                    author.short_name(),
                    data.conversation(path.chat)?.name
                );
                (
                    self.query.excerpt(&message_words(message)).into(),
                    Some(detail.into()),
                )
            }
            Choice::AllMessages => {
                let count = self.message_count.to_string();
                (text_with("switcher.all_messages", "count", &count), None)
            }
            Choice::Run(command) => {
                shortcut = command.shortcut().and_then(|action| {
                    Kbd::binding_for_action(action.as_ref(), Some("Shell"), window)
                });
                (command.label(data, cx), command.detail(data))
            }
        };
        Some(Row {
            choice,
            label,
            detail,
            shortcut,
            words,
        })
    }
}

impl Row {
    fn render(&self, workspace: &Entity<Workspace>, cx: &App) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let is_done = matches!(self.choice, Choice::Go(Hit::Task(id))
            if workspace.read(cx).task(id).is_some_and(|task| task.status == TaskStatus::Done));
        h_flex()
            .flex_1()
            .min_w_0()
            .h(rems(2.125))
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(rems(LEADING))
                    .child(self.leading(workspace.read(cx), cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .type_row()
                    .when(is_done, |label| label.text_color(muted))
                    .map(|label| match &self.words {
                        Some(words) => label.child(found_text(self.label.clone(), words, cx)),
                        None => label.child(self.label.clone()),
                    }),
            )
            .children(self.detail.clone().map(|detail| {
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .child(detail)
            }))
            .children(self.shortcut.clone())
    }

    fn leading(&self, data: &Workspace, cx: &App) -> AnyElement {
        let tile = |icon: AppIcon, key| {
            IconTile::new(Icon::new(icon), app_tokens(cx).pastel(key), LEADING).into_any_element()
        };
        match self.choice {
            Choice::Go(Hit::Channel(id) | Hit::Group(id)) => div()
                .children(
                    data.conversation(id)
                        .map(|chat| conversation_tile(chat, LEADING, cx)),
                )
                .into_any_element(),
            Choice::Go(Hit::Project(id)) => tile(AppIcon::FolderKanban, id.0 + 1),
            Choice::Go(Hit::Member(id)) => div()
                .children(
                    data.member(id)
                        .map(|member| PersonToken::new(member).size(TokenSize::Medium)),
                )
                .into_any_element(),
            Choice::Go(Hit::Task(id)) => div()
                .children(data.task(id).map(|task| StatusGlyph::of(task, data)))
                .into_any_element(),
            Choice::Go(Hit::Doc(_)) => tile(AppIcon::NotebookText, 3),
            Choice::Go(Hit::File(place, id)) => div()
                .children(
                    data.file_at(place, id)
                        .map(|file| FileThumb::new(file, LEADING)),
                )
                .into_any_element(),
            Choice::Read(path) => div()
                .children(
                    data.known_message(path)
                        .and_then(|message| Actor::of(message.author, data))
                        .map(|author| author.token(TokenSize::Medium)),
                )
                .into_any_element(),
            Choice::AllMessages => Icon::new(AppIcon::Search)
                .small()
                .text_color(cx.theme().muted_foreground)
                .into_any_element(),
            Choice::Run(command) => Icon::new(command.icon())
                .small()
                .text_color(cx.theme().muted_foreground)
                .into_any_element(),
        }
    }
}

impl Render for Switcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let groups = self.groups.iter().map(|group| {
            CommandGroup::new().label(text(group.heading)).items(
                group
                    .choices
                    .iter()
                    .filter_map(|choice| self.item(*choice, window, cx)),
            )
        });
        // The palette keeps its callbacks, so a strong handle would keep both alive.
        let this = cx.weak_entity();
        let is_asked = !self.query.is_blank();
        let note = match self.reach {
            Reach::Looking if is_asked => Some("search.looking"),
            Reach::OnlyLoaded if is_asked => Some("search.only_loaded"),
            _ => None,
        };
        let no_match = if note == Some("search.looking") {
            "search.looking"
        } else {
            "switcher.no_match"
        };
        let palette = groups
            .fold(Palette::new(&self.palette), Palette::group)
            // The order says which result is best, so the kit must not filter.
            .filterable(false)
            .bordered(false)
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().background)
            .large()
            .max_h(rems(26.))
            .placeholder(text("switcher.placeholder"))
            .empty(move |_, _, cx| {
                div()
                    .py_10()
                    .w_full()
                    .text_center()
                    .type_row()
                    .text_color(cx.theme().muted_foreground)
                    .child(text(no_match))
            })
            .on_query(cx.listener(|this, _: &str, _, cx| {
                this.reselect = None;
                this.ask(cx);
                this.refresh(cx);
            }))
            .on_confirm(move |path, _, cx| {
                // An error means the switcher closed.
                _ = this.update(cx, |this, cx| {
                    if let Some(choice) = this.choice_at(path) {
                        cx.emit(SwitcherEvent::Chosen(choice));
                    }
                });
            });
        div()
            .id("switcher")
            .test_support()
            .key_context(CONTEXT)
            .on_action(cx.listener(|_, _: &ToggleSwitcher, _, cx| {
                cx.emit(SwitcherEvent::Dismissed);
            }))
            .on_action(cx.listener(|this, _: &OpenBeside, _, cx| {
                if let Some(choice) = this.selected(cx) {
                    cx.emit(SwitcherEvent::Beside(choice));
                }
            }))
            .child(palette)
            .children(note.map(|note| {
                div()
                    .id("switcher-note")
                    .test_support()
                    .px_4()
                    .py_2()
                    .type_meta()
                    .text_color(cx.theme().muted_foreground)
                    .child(LiveRegion::new("switcher-reach", text(note)))
            }))
            .when(self.reselect.is_some(), |switcher| {
                switcher.child(Self::watch_rows(cx))
            })
    }
}

/// Opens `switcher` above everything else.
pub fn open(switcher: Entity<Switcher>, window: &mut Window, cx: &mut App) {
    let field = switcher.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(gpui_kit::px(640.))
            .p_0()
            .close_button(false)
            .entrance(gpui_kit::component::dialog::DialogEntrance::None)
            .child(switcher.clone())
    });
    field.focus_handle(cx).focus(window, cx);
}
