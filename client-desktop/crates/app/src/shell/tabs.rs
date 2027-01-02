//! The sides of a conversation and of a project, and the documents in them.

use std::collections::HashMap;

use gpui_kit::{AnyView, App, AppContext, Context, Entity, Focusable, Window};
use inupm_chat::Parcel;
use inupm_docs::{DocEvent, DocView, DocsEvent, DocsView};
use inupm_domain::{
    ChatTab, ConversationId, DocHome, DocId, FileId, FilePlace, FileScope, ProjectId, page::parts,
};
use inupm_files::{FilesEvent, FilesView, open_viewer};
use inupm_search::SearchKind;
use inupm_tasks::{ProjectTab, Scope, title_from};
use inupm_ui::files::is_shown;

use super::{Mode, Place, Shell, Subject, tasks::TaskSource};
use crate::panel::Panel;

/// Every one is built on its first visit, then kept with its words and its
/// selection.
#[derive(Default)]
pub(super) struct Pages {
    /// The side of every conversation that was open.
    pub(super) chat_tabs: HashMap<ConversationId, ChatTab>,
    files: HashMap<FileScope, Entity<FilesView>>,
    lists: HashMap<DocHome, Entity<DocsView>>,
    pub(super) docs: HashMap<DocId, Entity<DocView>>,
}

impl Pages {
    pub(super) fn refresh_text(&self, window: &mut Window, cx: &mut App) {
        for files in self.files.values() {
            files.update(cx, |files, cx| files.refresh_text(window, cx));
        }
        for list in self.lists.values() {
            list.update(cx, |list, cx| list.refresh_text(window, cx));
        }
        for doc in self.docs.values() {
            doc.update(cx, |doc, cx| doc.refresh_text(window, cx));
        }
    }
}

impl Shell {
    /// The files of a conversation or a project, once someone looked at them.
    pub fn files(&self, scope: FileScope) -> Option<&Entity<FilesView>> {
        self.pages.files.get(&scope)
    }

    /// The list of documents of a channel or a project, once it was visited.
    pub fn docs(&self, home: DocHome) -> Option<&Entity<DocsView>> {
        self.pages.lists.get(&home)
    }

    /// The document on screen.
    pub fn doc(&self) -> Option<&Entity<DocView>> {
        match (self.mode, self.place) {
            (Mode::Work, Place::Doc(id)) => self.pages.docs.get(&id),
            _ => None,
        }
    }

    /// The page that a place belongs to, which is what the sidebar lists.
    pub(super) fn base(&self, cx: &App) -> Place {
        match self.here() {
            Place::Files(project) | Place::Docs(project) => Place::Tasks(Scope::Project(project)),
            Place::Doc(id) => match self.workspace.read(cx).doc(id).map(|doc| doc.home) {
                Some(DocHome::Channel(chat)) => Place::Conversation(chat),
                Some(DocHome::Project(project)) => Place::Tasks(Scope::Project(project)),
                None => self.place,
            },
            place => place,
        }
    }

    /// Whether the messages of a conversation are on screen.
    pub(super) fn is_reading(&self, id: ConversationId, cx: &App) -> bool {
        self.is_on_screen(id) && self.shows_messages(id, cx)
    }

    /// Whether the messages are the side of a conversation that is open, here
    /// and by what the workspace knows.
    pub(super) fn shows_messages(&self, id: ConversationId, cx: &App) -> bool {
        let known = self.workspace.read(cx).chat_tab(id);
        [known, self.side_of(id, cx)] == [ChatTab::Messages; 2]
    }

    // Sides

    /// Shows a side of the conversation or the project on screen.
    pub fn show_tab(&mut self, tab: ChatTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::Work {
            return cx.propagate();
        }
        self.is_animated = false;
        let base = match self.base(cx) {
            // A call belongs to its conversation.
            Place::Call => {
                let chat = self.workspace.read(cx).my_call();
                let chat = chat.and_then(|call| call.chat);
                chat.map_or(Place::Call, Place::Conversation)
            }
            place => place,
        };
        match base {
            Place::Conversation(id) => {
                let data = self.workspace.read(cx);
                let chat = data.conversation(id);
                if !chat.is_some_and(|chat| ChatTab::of(chat, data).any(|it| it == tab)) {
                    return cx.propagate();
                }
                if self.here() == Place::Conversation(id) {
                    self.show_chat_tab(id, tab, window, cx);
                } else {
                    self.mark(cx, |workspace| workspace.set_chat_tab(id, tab));
                    self.go(Place::Conversation(id), window, cx);
                }
            }
            Place::Tasks(Scope::Project(project)) => match tab {
                ChatTab::Messages => cx.propagate(),
                ChatTab::Files => self.go(Place::Files(project), window, cx),
                ChatTab::Docs => self.go(Place::Docs(project), window, cx),
                ChatTab::Tasks => self.open_tasks(Scope::Project(project), window, cx),
            },
            Place::Search => {
                let kind = match tab {
                    ChatTab::Messages => SearchKind::Messages,
                    ChatTab::Files => SearchKind::Files,
                    ChatTab::Docs => SearchKind::Docs,
                    // What people say about tasks.
                    ChatTab::Tasks => SearchKind::Comments,
                };
                if let Some(search) = &self.search {
                    search.update(cx, |search, cx| search.show(kind, cx));
                }
            }
            _ => cx.propagate(),
        }
    }

    pub(super) fn show_project_tab(
        &mut self,
        project: ProjectId,
        tab: ProjectTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = match tab {
            ProjectTab::Tasks => Place::Tasks(Scope::Project(project)),
            ProjectTab::Files => Place::Files(project),
            ProjectTab::Docs => Place::Docs(project),
        };
        self.go(place, window, cx);
    }

    /// Turns to another side of the conversation on screen. Messages count as
    /// read once they are out of sight.
    fn show_chat_tab(
        &mut self,
        id: ConversationId,
        tab: ChatTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.read(cx).chat_tab(id) != tab || self.side_of(id, cx) != tab {
            self.leave_messages(id, cx);
            self.mark(cx, |workspace| workspace.set_chat_tab(id, tab));
            self.settle_side(id, cx);
            self.enter_conversation(id, cx);
            self.show_chat_page(id, window, cx);
            self.dress(window, cx);
            self.come_back(cx);
        }
        self.focus_main(window, cx);
        cx.notify();
    }

    /// Opens a conversation at its messages, whatever was open in it before.
    pub(super) fn open_messages(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_on_screen(id) {
            self.show_chat_tab(id, ChatTab::Messages, window, cx);
        } else if self.workspace.read(cx).is_visible(id) {
            self.mark(cx, |workspace| {
                workspace.set_chat_tab(id, ChatTab::Messages)
            });
        }
        self.open_conversation(id, window, cx);
    }

    /// Someone sees the messages now.
    pub(super) fn enter_conversation(&self, id: ConversationId, cx: &mut Context<Self>) {
        if self.returning.is_behind {
            return;
        }
        if self.shows_messages(id, cx) {
            self.workspace.update(cx, |workspace, cx| {
                workspace.enter(id);
                cx.notify();
            });
        }
    }

    /// Chooses the side that a conversation opens with. Whether someone sees
    /// its messages depends on that.
    pub(super) fn settle_side(&mut self, id: ConversationId, cx: &App) {
        let returned = self.take_side(id, cx);
        let tab = returned.unwrap_or_else(|| self.workspace.read(cx).chat_tab(id));
        self.pages.chat_tabs.insert(id, tab);
    }

    /// Puts the open side below the name of the conversation.
    pub(super) fn show_chat_page(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.side_of(id, cx);
        let page: Option<AnyView> = match tab {
            ChatTab::Messages => None,
            ChatTab::Files => Some(self.ensure_files(FileScope::Chat(id), window, cx).into()),
            ChatTab::Docs => Some(self.ensure_docs(DocHome::Channel(id), window, cx).into()),
            ChatTab::Tasks => {
                self.ensure_tasks(Scope::Channel(id), window, cx);
                self.tasks
                    .get(&Scope::Channel(id))
                    .map(|tasks| tasks.clone().into())
            }
        };
        let view = self.view_of(id).clone();
        view.update(cx, |chat, cx| chat.set_page(tab, page, cx));
    }

    /// Builds what a place shows, for the places of this file.
    pub(super) fn ensure_page(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (project, page) = match place {
            Place::Tasks(Scope::Project(project)) => (project, None),
            Place::Files(project) => {
                let files = self.ensure_files(FileScope::Project(project), window, cx);
                (project, Some((ProjectTab::Files, files.into())))
            }
            Place::Docs(project) => {
                let docs = self.ensure_docs(DocHome::Project(project), window, cx);
                (project, Some((ProjectTab::Docs, docs.into())))
            }
            Place::Doc(id) => return self.ensure_doc(id, window, cx),
            _ => return,
        };
        let scope = Scope::Project(project);
        self.ensure_tasks(scope, window, cx);
        if let Some(tasks) = self.tasks.get(&scope) {
            tasks.update(cx, |tasks, cx| tasks.set_page(page, cx));
        }
    }

    /// Moves the keyboard to a page of this file. Returns false if none is on
    /// screen.
    pub(super) fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (files, docs) = match self.here() {
            Place::Conversation(id) => match self.side_of(id, cx) {
                ChatTab::Messages => return false,
                ChatTab::Files => (Some(FileScope::Chat(id)), None),
                ChatTab::Docs => (None, Some(DocHome::Channel(id))),
                ChatTab::Tasks => {
                    let Some(tasks) = self.tasks.get(&Scope::Channel(id)) else {
                        return false;
                    };
                    tasks.focus_handle(cx).focus(window, cx);
                    return true;
                }
            },
            Place::Files(project) => (Some(FileScope::Project(project)), None),
            Place::Docs(project) => (None, Some(DocHome::Project(project))),
            Place::Doc(id) => {
                let Some(doc) = self.pages.docs.get(&id) else {
                    return false;
                };
                doc.focus_handle(cx).focus(window, cx);
                return true;
            }
            _ => return false,
        };
        if let Some(files) = files.and_then(|scope| self.pages.files.get(&scope)) {
            files.update(cx, |files, cx| files.focus(window, cx));
            return true;
        }
        if let Some(docs) = docs.and_then(|home| self.pages.lists.get(&home)) {
            docs.update(cx, |docs, cx| docs.focus(window, cx));
            return true;
        }
        false
    }

    // Files

    fn ensure_files(
        &mut self,
        scope: FileScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<FilesView> {
        if let Some(files) = self.pages.files.get(&scope) {
            return files.clone();
        }
        let files = cx.new(|cx| FilesView::new(self.workspace.clone(), scope, window, cx));
        self.subscriptions.push(
            cx.subscribe_in(&files, window, |this, _, event, window, cx| match event {
                FilesEvent::ShowPicture { pictures, first } => {
                    this.show_pictures(pictures.clone(), *first, window, cx);
                }
                FilesEvent::Visit(place) => this.visit_file(*place, window, cx),
            }),
        );
        self.pages.files.insert(scope, files.clone());
        files
    }

    /// Shows a picture large, among the others sent there.
    pub(crate) fn show_picture(
        &self,
        place: FilePlace,
        file: FileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let scope = match place {
            FilePlace::Message(path) => Some(FileScope::Chat(path.chat)),
            FilePlace::Comment(task, _) | FilePlace::Task(task) => Some(FileScope::Task(task)),
            FilePlace::Approval(_) | FilePlace::Draft(_) => None,
        };
        // The newest comes first in a list, but the right arrow goes on in time.
        let sent = scope.map_or_default(|scope| data.files(scope));
        let sent = sent.into_iter().rev().filter(|it| is_shown(it.file));
        let mut pictures: Vec<_> = sent.map(|it| (it.place, it.file.id)).collect();
        if !pictures.iter().any(|(_, id)| *id == file) {
            let near = data.files_at(place).into_iter().filter(|it| is_shown(it));
            pictures = near.map(|it| (place, it.id)).collect();
        }
        self.show_pictures(pictures, file, window, cx);
    }

    fn show_pictures(
        &self,
        pictures: Vec<(FilePlace, FileId)>,
        first: FileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = cx.weak_entity();
        let visit = move |place, window: &mut Window, cx: &mut App| {
            // An error means the window closed.
            _ = shell.update(cx, |_, cx| {
                // The viewer gives the keyboard back as it closes.
                cx.defer_in(window, move |shell, window, cx| {
                    shell.visit_file(place, window, cx);
                });
            });
        };
        open_viewer(&self.workspace, pictures, first, visit, window, cx);
    }

    /// A picture opens large. Anything else leads to where it was sent, so
    /// nothing leaves the application by surprise.
    pub(crate) fn open_found_file(
        &mut self,
        place: FilePlace,
        file: FileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self.workspace.read(cx).file_at(place, file);
        if found.is_some_and(is_shown) {
            self.show_picture(place, file, window, cx);
        } else {
            self.visit_file(place, window, cx);
        }
    }

    /// Goes to where a file was sent.
    pub(crate) fn visit_file(
        &mut self,
        place: FilePlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match place {
            FilePlace::Message(path) => {
                self.uncover(window, cx);
                self.go_to_path(path, window, cx);
            }
            FilePlace::Comment(task, _) | FilePlace::Task(task) => {
                self.open_task(task, false, window, cx);
            }
            FilePlace::Approval(approval) => self.open_approval(approval, false, window, cx),
            FilePlace::Draft(place) => self.open_draft(place, window, cx),
        }
    }

    // Documents

    fn ensure_docs(
        &mut self,
        home: DocHome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocsView> {
        if let Some(docs) = self.pages.lists.get(&home) {
            return docs.clone();
        }
        let docs = cx.new(|cx| DocsView::new(self.workspace.clone(), home, window, cx));
        self.subscriptions.push(
            cx.subscribe_in(&docs, window, |this, _, event, window, cx| match *event {
                DocsEvent::Open(id) => this.open_doc(id, window, cx),
                DocsEvent::Create(home) => this.new_doc(home, window, cx),
            }),
        );
        self.pages.lists.insert(home, docs.clone());
        docs
    }

    fn ensure_doc(&mut self, id: DocId, window: &mut Window, cx: &mut Context<Self>) {
        if self.pages.docs.contains_key(&id) {
            return;
        }
        let doc = cx.new(|cx| DocView::new(id, self.workspace.clone(), window, cx));
        let events = cx.subscribe_in(&doc, window, |this, _, event, window, cx| match event {
            DocEvent::Leave(home) => this.open_docs(*home, window, cx),
            DocEvent::OpenTask(task) => {
                this.open_task(*task, false, window, cx);
                this.is_animated &= !window.last_input_was_keyboard();
            }
            DocEvent::OpenPerson(member) => {
                this.open_panel(Panel::Person(*member), window, cx);
            }
            DocEvent::Apart(id) => this.open_apart(Subject::Doc(*id), window, cx),
            DocEvent::Share(id) => this.open_parcel(Parcel::Doc(*id), window, cx),
            DocEvent::MakeTask(id, part) => this.make_task_of_line(*id, *part, window, cx),
            DocEvent::Lost(id, words) => this.tell_lost(*id, words, window, cx),
        });
        // Its history is loaded while it is open.
        let looks = cx.observe(&doc, |this, _, cx| this.tell_looks(cx));
        self.subscriptions.extend([events, looks]);
        self.pages.docs.insert(id, doc);
    }

    pub fn open_doc(&mut self, id: DocId, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.read(cx).doc(id).is_some() {
            self.go(Place::Doc(id), window, cx);
            self.mark(cx, |workspace| workspace.read_doc(id));
        }
    }

    /// Shows the documents of a channel or a project.
    pub fn open_docs(&mut self, home: DocHome, window: &mut Window, cx: &mut Context<Self>) {
        match home {
            DocHome::Channel(id) => {
                self.mark(cx, |workspace| workspace.set_chat_tab(id, ChatTab::Docs));
                self.go(Place::Conversation(id), window, cx);
            }
            DocHome::Project(project) => self.go(Place::Docs(project), window, cx),
        }
    }

    /// Starts a document with nothing in it, ready to be written.
    pub fn new_doc(&mut self, home: DocHome, window: &mut Window, cx: &mut Context<Self>) {
        let created = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.create_doc(home, "", "")
        });
        let Some(id) = created else {
            return;
        };
        self.go(Place::Doc(id), window, cx);
        if let Some(doc) = self.doc().cloned() {
            doc.update(cx, |doc, cx| doc.edit(window, cx));
        }
    }

    /// Where a new document would go from here.
    pub(super) fn doc_home_here(&self, cx: &App) -> Option<DocHome> {
        let home = match self.base(cx) {
            Place::Conversation(id) => DocHome::Channel(id),
            Place::Tasks(Scope::Project(project)) => DocHome::Project(project),
            _ => return None,
        };
        self.workspace.read(cx).can_write_docs(home).then_some(home)
    }

    /// Turns away from the document on screen, and forgets the ones that are
    /// gone. Going back must not lead to them.
    pub(super) fn leave_doc(&mut self, cx: &mut Context<Self>) {
        let Place::Doc(id) = self.place else {
            return;
        };
        if let Some(doc) = self.pages.docs.get(&id) {
            let is_elsewhere = Self::is_shown_elsewhere(Place::Doc(id), cx);
            doc.update(cx, |doc, cx| doc.leave(is_elsewhere, cx));
        }
        let data = self.workspace.read(cx);
        let is_there = |place: &Place| !matches!(place, Place::Doc(id) if data.doc(*id).is_none());
        self.back.retain(is_there);
        self.forward.retain(is_there);
        self.visited.retain(is_there);
    }

    /// Opens the form for a task with the words of a line. The line names the
    /// task afterwards.
    fn make_task_of_line(
        &mut self,
        id: DocId,
        part: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let Some(doc) = data.doc(id) else {
            return;
        };
        let body = doc.body().clone();
        let Some(line) = parts(&body).into_iter().nth(part) else {
            return;
        };
        let project = match doc.home {
            DocHome::Project(project) => Some(project),
            DocHome::Channel(chat) => data.channel_project(chat),
        };
        let Some(mut draft) = self.blank_draft(project, window, cx) else {
            return;
        };
        draft.title = title_from(&line.text);
        self.open_new_task(draft, Some(TaskSource::Line(id, part, body)), window, cx);
    }
}
