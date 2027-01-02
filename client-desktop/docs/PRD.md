# inupm: product requirements

Status: draft for review, 2026-12-24. `inupm` is a working name.
Visual rules live in [DESIGN.md](DESIGN.md).

## 1. Problem

Company teams discuss work in one app and track it in another. Decisions stay in chat, tasks lose their context, and nobody can tell who is free to talk without interrupting them.

inupm puts conversation, tasks, and presence in one native desktop app:

1. A message becomes a task without leaving the conversation.
2. The task stays visible in the conversation and shows its live status.
3. The same people and rooms appear in a virtual office, one switch away.

## 2. Users

General companies, across departments. Many users are not technical.

| User | Main need |
|---|---|
| Team member | Know what is theirs, reply, hand work over |
| Team lead | See what is stuck and who has it |
| Operations, finance, HR | Follow a few channels without learning a complex tool |

Consequences: every action works with the pointer and has a visible label or menu entry. Shortcuts speed things up but are never the only way.

## 3. Scope of the UI phase

Everything starts from mock data and stays on this computer (6.22). macOS 15+ first; the code stays portable.

**In:** shell, chat, files, documents, tasks, goals, approval requests, inbox, quick switcher, settings, virtual office, calls and planned meetings without sound or picture, notices inside the window and of the system, automation, slash commands, example apps, roles, invitations, several accounts and workspaces with one way to sign up and sign in on mock data, do not disturb, sample colleagues that answer, saving to disk with export and import, light and dark themes, Indonesian and English.

**Out:** backend, real accounts and email, sync, real audio or video, map editor, AI assistant, real integrations, mobile.

### Milestones

| # | Contents | Gate |
|---|---|---|
| M0 Foundation | Theme, shell, chat screen, office performance spike | **Design review by the owner** |
| M1 Tasks | List, board, calendar, detail, My tasks, message to task | Main loop works end to end |
| M2 Triage | Inbox, quick switcher | Inbox can be cleared by keyboard alone |
| M3 Office | Full office described in 6.9 | Every map action also works in the list view |
| M4 Polish | Accessibility, empty and error states, performance | Budgets in section 8 measured |

## 4. Object model

```text
Workspace
├── Member ── Presence
├── Channel ──(optional link)── Project
├── Document (of a channel or a project) ──┬── Version[]
│                                         └── Comment[] (on a line or the page) ── Answer[]
├── Direct conversation (one other person) or group (several)
├── Team ── Member[]
├── Custom emoji
├── Scheduled message (for a conversation or a thread)
├── Tag
├── Saved view (for a project or My tasks)
├── Goal ──┬── Key result[] (a number, or the linked tasks)
│          ├── Check-in[]
│          └── Project[] and Task[]
├── Approval ──┬── Approver[] ── Answer
│              └── Task and Message (both optional)
├── Project ──┬── Status[] (each of one built-in kind)
│             ├── Field[] ── Option[]
│             └── Template[]
├── Project ── Task ──┬── Change[] (its history)
│                      ├── Field value[]
│                      ├── Repeat ── the next Task
│                      ├── Subtask (a task too)
│                      ├── Relation ── Task (related, blocked by, blocks)
│                      ├── Owner and Helper[] (members)
│                      ├── Step[] (owner and due date optional)
│                      ├── Comment[] ── Reaction[], answered comment
│                      └── Tag[]
├── Call (in a conversation, a room, or both) ──┬── Caller[] (members)
│                                              ├── Document (its notes)
│                                              └── Task[]
├── Meeting (of a conversation) ──┬── Member[]
│                                 ├── Room (optional)
│                                 └── Call (once someone joined)
└── Floor ── Room ──(optional)── Channel
             └── Desk ── Member

Conversation ── Message ── Thread
Message, Comment, Task, Draft ── File[]
Message ── Document (a shared card)
Message ──Link── Task
InboxItem ── source (Message | Task | Comment | Approval | Goal | Document comment)
```

- IDs are typed and stable. Selection follows the ID, never the row position.
- There is one record per task. Chat, list, board, calendar, and office read the same record.
- A `Link` has two ends, so a message and its task always show each other. A message is about one task at most; a task can have many messages.
- A channel can belong to one project, and a project can have several channels.
- A project has a name and a prefix for the keys of its tasks ("PG" in PG-214), both unique, and can be archived. The prefix never changes.
- A room does not need a channel, and a channel does not need a room.
- A conversation knows its members. A channel is open or private, has at least one manager, says who may post, and can be archived.

## 5. Main loop

1. Rani writes "Alur gudang masih membingungkan" in `#peluncuran-q1`.
2. Bima chooses **Jadikan tugas…** on that message. The title is prefilled.
3. The task slip appears under the message. The details of the task list the message.
4. Bima moves the task on the board. The slip in chat changes with it.
5. Undo after step 3 removes both the task and the slip.

## 6. Features

Every screen defines: empty, long text, light, dark, and minimum window size. Loading states exist only where something really waits.

### 6.1 Shell

Title bar, rail, sidebar, work surface, and one right panel (thread, task, person, room, or the details of a conversation).

- The right panel shows one thing at a time and is resizable from 320 to 480.
- Below 1240 wide the right panel overlays the work surface. Below 1080 the sidebar collapses. With two conversations beside each other the limits are 1600 and 1200.
- **Two conversations** stand beside each other with **Buka berdampingan** in the menu of a sidebar row, Cmd+click, or Cmd+Enter on a row or in the quick switcher. Each side has its own tabs, composer, draft, and way back, and the line between them can be dragged. Clicking a side or typing there makes it the active one: opening a conversation, Option+Up and Down, Cmd+F, Cmd+1 to 4, and the details act on it. Opening what already stands on a side goes to that side. The cross or Cmd+W closes a side and gives its room to the other. A page such as Tugas hides the right side until a conversation is open again.
- **Buka di jendela baru** gives a conversation, task, or document a window of its own: from the menu of a sidebar row, the header of the task panel, the menu of a document, or the quick switcher. All windows show the same data at once. The same thing never opens twice. Such a window has no rail, sidebar, or office. Cmd+W closes it, saves what was typed in a task or document, and brings the main window back. Closing the main window ends the application.
- Not possible yet: more than two conversations in one window and a page of tasks beside a conversation.
- The **Kerja | Kantor** switch keeps drafts, open panels, and scroll position.

### 6.2 Channel and direct messages

States: grouped messages, unread divider, edited, deleted, sending, sent, failed.

- Messages from one sender within 5 minutes form a group.
- Your own messages can be edited in place and deleted, in the timeline and in threads. An edited message says so, unless it was never sent.
- Deleting asks nothing and offers undo. A message with replies leaves "Pesan ini sudah dihapus." behind, so the thread stays. A task made from it stays too.
- Six drawn reactions stand first: agree, love, done, seen, celebrate, funny. The plus after them opens the emoji panel, so any emoji can be a reaction. A click on one joins in or steps back. Its name and everyone who gave it show under the pointer and with the keyboard on it.
- Reactions of others to your message are one item in the inbox, however many there are. It lights no dot.
- When the last reply leaves a deleted message, its place goes too. Undo works in any order.
- Several edits can be open at once, and an open edit survives a change of conversation. Typing goes on in it after it scrolled out of view.
- 10,000 messages scroll without visible hitches.
- New messages never move a reader who has scrolled up. A "new messages" button appears.
- A failed message stays in place with "Belum terkirim", **Coba lagi**, and **Hapus**.
- Without a connection a quiet line above the composer says so, with the number of messages that wait. They go out in the order they were written once the connection is back. There is no server yet, so **Simulasi koneksi** in the settings under Sistem chooses between connected, offline, and failing.

**Finding and starting conversations**

- **Telusuri kanal** (Cmd+Shift+L, or the plus next to Kanal) lists every channel the member may know about: all, not joined, or archived. The keyboard stays in the field: Up and Down choose, Enter opens, Cmd+Enter joins.
- A channel can be read before joining. A bar stands where the composer would be, with **Gabung**, or **Buka lagi** in an archived channel. Nobody can write, react, edit, or delete there. Typing does nothing; Tab reaches the button.
- **Buat kanal…** asks for a name, and takes a purpose, people, and privacy. The form shows the name it will get, such as `#sif-malam`, and says when it is not free.
- **Obrolan baru…** (Cmd+N, or the plus next to Pesan langsung) chooses one person or several. The same people always lead to the same chat. A chat nobody wrote in leaves the sidebar once it is off screen, unless it holds a draft, a star, or a place in an own section.
- A private channel is invisible to everyone outside it: in the sidebar, the list, search, the inbox, and the office.
- The details (button in the header) show the purpose, the project, and the members, and offer mute, edit, add people, archive, and leave, as far as the member may do so. For a direct chat they are the profile of the other person.
- Leaving an open channel or archiving one stays on the page, where the bar takes it back. Leaving a private one goes to the last conversation and offers undo. The last member of a private channel can archive it, but not leave it.
- **Managers** ("Pengelola") look after a channel. They change its name, purpose, and visibility, choose who posts, link a project, remove people, name other managers, and archive or restore it. Whoever makes a channel is its first manager. A channel never loses its last one: if that person leaves, the member who has been there longest takes over.
- Everyone in an open channel can add people, in a private one only managers. In a group everyone can add and remove people, and two always stay.
- Adding someone to a chat between two people starts a new group. The old chat and its messages stay between the two.
- **Hanya pengelola yang menulis** closes a channel for posts of others. A sentence stands in place of the composer. Reactions and answers in threads stay possible.
- Each change leaves a line in the conversation: who did what, and when. These lines light no dot, count as nothing unread, and are not found by the search. Removing someone, archiving, and leaving offer undo, which takes the line away too.
- **A channel and its project:** the details of the channel name the project, and the overview of the project lists its channels. The tab Tugas shows the tasks of the project, and a task made from a message starts there.
- Not possible yet: asking to join a private channel.

**Keeping and passing on messages**

- **Sematkan** (P) keeps a message at hand for everyone in the conversation. It needs the right to write there. The header then shows a pin with the count, which opens the details, where every pin leads to its message. It lists the latest three, and a button shows the rest. Taking a pin away offers undo.
- **Simpan untuk nanti** (S) puts a message on the page **Disimpan** in the rail. Only the member sees that list. It also works in channels they only read. Enter goes to the message, E removes it with undo, Cmd+Z takes that back.
- A line above the message says that it is forwarded, pinned and by whom, or saved.
- A deleted message leaves both lists and returns with undo. What was saved in a private channel is hidden while the member is outside it.
- **Teruskan…** (F) asks for one conversation or person, and takes a note. A person without a chat gets one. The reader stays where they are, and undo takes the message back.
- A forwarded message is a copy of the text at that time, with its author, place, and time. Changing the original does not change the copy. A click goes to the original, if the reader may see it. The name of a private channel is shown only to its members.
- Before something from a private conversation is passed on, the dialog says what the recipient will see. Forwarding a forwarded message passes on the original, without the note.
- Replies in threads can be pinned, saved, and forwarded too. A message that was not sent cannot.
- Not possible yet: several destinations at once, forwarding into a thread, reminders, and a limit on forwarding from private channels.

**Messages and tasks**

- **Jadikan tugas…** (K) makes a task from a message. **Lampirkan ke tugas…** (A) puts a message on a task that exists. The list finds tasks by title or key and starts with open tasks of the project this conversation last made one in. Picking a task is the whole answer.
- **Lepas dari PG-209** in the same menu takes the message off again. Both offer undo.
- **Bagikan ke obrolan…** (F) on a task sends it to one conversation or person, with or without a note. The card in the message is live. The reader stays where they are, and undo takes the message back.
- If a shared task is deleted, the message keeps its last name and says that it is gone. A message sent to share a task always stays about that task.
- Search finds a shared task by its key and title. Undo works in any order: a message is about the newest of its tasks that still exists.
- The details of a task list the messages about it, oldest first, but only those the reader may see. The first three show, a button shows the rest, and each leads to its message.
- Replies in threads work the same way: they become a task, or join one that exists.
- Not possible yet: sharing into a thread, and dragging a task into a chat.

**Arranging the sidebar**

- The menu of a conversation opens with the right mouse button, Shift+F10 on its row, or the button that appears under the pointer. It is there for every conversation the member is in.
- **Beri bintang** moves it to the group Berbintang at the top. The group exists only while it has something in it.
- **Tandai belum dibaca** puts the line "Baru" above the last message. The mark survives leaving the conversation and ends with the next visit, with writing there, or with **Tandai sudah dibaca**. It shows even in a muted conversation.
- **Tandai belum dibaca dari sini** (U) in the menu of any earlier message puts the line above that one.
- **Bisukan** does the same as the switch in the details and the settings.
- **Pindahkan ke** moves it to one of the member's own sections or back to Kanal or Pesan langsung. A star wins over a section, which the conversation returns to when the star goes.
- Own sections stand between Berbintang and Kanal. They are made from the plus next to Kanal or while moving a conversation. Their menu renames, moves, and deletes them. Deleting keeps the conversations and offers undo. A name has 40 characters at most, and the dialog says so.
- A click on a heading folds its group, and this is remembered while the application runs. A folded group still shows the open conversation and those with something unread, and says how many it hides.
- Rows are dragged to another place in their group, into another group, or onto Berbintang. Own sections are dragged by their heading. A line shows where something lands, and Escape cancels. Channels and chats do not mix outside own sections.
- Option+Shift+Up and Down do the same from the keyboard, on a row or the heading of an own section. At the end of its group a row goes on into the next one.
- Each group is sorted by hand, by the latest message, or by name, from the menu of its heading. Moving a row by hand turns the first of these on.
- The button next to the search field, or Cmd+Shift+U, lists only what is unread, across all groups. The open conversation stays in the list.
- Option+Up and Option+Down follow the order on screen.
- Not possible yet: moving projects.

### 6.3 Composer

- Enter sends. Shift+Enter adds a line. Enter during IME composition does not send.
- Each conversation, thread, and task keeps its own draft in the workspace. The conversation shows a pencil in the sidebar once it is off screen.
- **Draf** in the sidebar lists all of them, the one changed last first, and scheduled messages in a section of their own. Opening one puts the keyboard after its last word. A deleted draft returns with undo, but never over newer words.
- `@` offers members above the field. Every word of a name counts, and those called by it come first. Up and Down choose, Enter or Tab inserts, Escape closes the list and nothing else. Once a name is complete, Enter sends.
- People who share a first name are told apart: the list shows full name and role, and the message gets the full name. A bare first name that two people share calls nobody.
- Marks for formats are typed or set with a shortcut or the menu: `*bold*`, `_italic_`, `~struck~`, `` `code` ``, `- ` and `1. ` lists, and code between lines of three backticks. The field shows the marks, the message shows the result.
- A mark counts only at the edge of a word and closes on the same line, so `5 * 3`, `nama_file`, `~/foto.zip`, `^_^`, and web addresses stay as typed. A shortcut never adds marks that would have no effect.
- Threads, edited messages, and comments on tasks work the same way. The inbox and task titles show the text without marks.

**Emoji**

- The button in every composer, also in threads and comments, opens a panel: search by Indonesian or English name, the ones used last, those of the company, then about 400 others in eight groups. The keyboard stays in the field: the arrow keys move in the grid, Enter picks, Escape closes.
- `:` and two letters offer emoji by name above the field, like `@` offers people. A time such as 14:30 stays as typed.
- The company can add emoji of its own under Pengaturan > Emoji: an image from this computer up to 512 KB, and a name of at most 24 characters. They work in text as `:nama:` and as reactions. An animated image shows its first frame. Deleting offers undo; until then, messages show the name.

**Mentions of groups**

- `@kanal` calls everyone in the conversation, `@sini` those who are not away or offline, and `@nama-tim` a team. A group never reaches someone outside the conversation.
- Teams are made, renamed, filled, and deleted under Pengaturan > Tim. Deleting and changing offer undo. The name of a deleted team stays in old messages and calls nobody.
- Before a message calls more than five people, a line in the composer says how many, and the button reads **Kirim ke 11 orang**. Enter sends, Escape or typing goes back.
- Not possible yet: groups in comments on tasks.

**Send later**

- The clock next to the send button offers tomorrow 09.00, Monday 09.00, and a date and time of your own. It works for messages and thread replies. Undo gives the words back to the field.
- A line above the composer says when the next one goes out and leads to the list on **Draf**. There each can be edited, sent at once, moved, or cancelled, all with undo.
- **How it is sent in this phase:** by a timer in the running app. Nothing is sent while the app is closed; what became due goes out at the next start, and a notice says how many messages that were. The same happens on switching to another workspace. **Kirim sekarang** does not depend on any of this. Real delivery needs a server.
- A message whose channel was archived or left in the meantime stays in the list and says that it cannot be sent.

**Files**

- The paperclip (Cmd+Shift+A), a drop on the conversation, the thread, or the task panel, and pasting add files. They wait in the composer with a small picture, name, size, and a remove button, and belong to the draft.
- A message takes 10 files of at most 500 MB each. A folder, an empty, missing, unreadable, or too large file is refused with a sentence that says which and why; the others stay.
- Images show in the message. One stands alone at its own shape, several as squares. An animated GIF plays only while it is in view and animations are allowed; otherwise it stands still with a play button. Images above 25 MB show as a card.
- The emoji panel has a tab with ten GIFs drawn for this project. Choosing one sends it at once and leaves the draft alone. An outside GIF service is left out on purpose: it would learn what people search for at work, and bring pictures nobody here has seen.
- A click opens the viewer: Left and Right go through the pictures of the conversation, O opens it with the system, Cmd+C copies, R shows it in its folder, M goes to its message, Escape closes.
- Any other file is one card with its kind, name, and size. A click opens it with the system.
- Your own files can be taken out of a sent message or comment as long as something is left to say. Undo puts them back.
- Files are read outside the main thread and nothing leaves this computer. Only the path of a chosen file is kept, so a file that was moved later says so.

**Commands**

- A `/` at the start of a message or reply, as the empty field says, lists the commands, like `@` lists people. Each has an Indonesian and an English name, and both always work: `/tugas`, `/ingatkan`, `/persetujuan`, `/rapat`, `/panggil`, `/status`, `/bisukan`, `/undang`, `/kirimnanti` (`/task`, `/remind`, `/approval`, `/meeting`, `/call`, `/status`, `/mute`, `/invite`, `/sendlater`).
- Each opens or does what the application offers anyway, with the text after it as the input. `/ingatkan` makes a task of your own for the next morning. `/panggil` calls here, or the one person whose name follows.
- The words stay in the draft until the form they opened is confirmed. Status and mute offer undo.
- A command that is not possible in a conversation is not listed there. An unknown one is explained below the field; sending once more makes it a normal message. A path such as `/usr/bin` is a message at once.

### 6.4 Thread

- Opens in the right panel. The channel keeps its scroll position.
- Escape closes it and returns focus to the message.
- **Kirim juga ke #kanal** below the composer also puts the reply into the conversation, where it names the thread and leads to it. Both are the same message: editing, reactions, and deleting apply to both.
- Whoever starts a thread, replies in it, or is mentioned there follows it. The bell in the panel follows or stops.
- **Utas** in the sidebar (Cmd+Shift+T) lists the followed threads, those with new replies first. Each card shows the first message and the latest replies, and is answered in place or opened in the panel. An answer in place shares its draft with the panel. Unfollowing offers undo. The order stays while the page is open.

### 6.5 Tasks

Kinds of status: not started, in progress, in review, blocked, done. A project starts with one status of each and can have its own. Priority is shown only for high and urgent.

- **Projects:** made from the plus next to Proyek, the menu of the workspace, or the quick switcher. The form suggests a prefix from the name: 2 to 5 capital letters. A digit would make "pg21" unclear; older prefixes with one stay. A new project opens empty and offers its first task. Its menu in the sidebar and its settings rename and archive it. Guests can do none of this, and "Pribadi" can be neither renamed nor archived.
- **Details of a project:** whom it is for, its category, the day it should be done, and how people say it goes (Sesuai rencana, Berisiko, Tertinggal). A project has one category, typed freely, with those in use to choose from. Set from its menu, the page of all projects, or the line at the top of Ringkasan. Nothing computes them, and guests do not see them. "Pribadi" has none.
- **Members of a project:** "Anggota proyek…" in its menu and "Anggota proyek" in Ringkasan say who works on a shared project, and with **Hanya anggota proyek** whether only they see it. Every project starts open. Until someone fills the list, whoever has open tasks is chosen already, and the form warns about people with tasks who would lose sight of them. Owners and admins always see every shared project. A restricted one has a lock in the sidebar and says "Hanya anggota". Only who sees a project can be given its tasks or is offered after an @ there. Nobody can change this of "Pribadi" or of an archived project.
- **Guests in a project** read its tasks, files, and documents and comment on them. They make, change, and delete nothing there, set up nothing, and see "Hanya baca dan komentar" below the name. What they make for themselves goes to "Pribadi". They see a project that they are a member of, and an open one through a channel of theirs.
- **Status updates:** "Catatan status" in Ringkasan opens the log of a shared project in the right panel, newest first. An update is how the project goes and a note of at most 2,000 characters, and it also sets the health of the project. People delete only their own, with undo. Guests do not have it, an archived project shows it without changes, and it exists only in a workspace on a server.
- **Report:** "Salin laporan" in Ringkasan copies how a project is doing as plain text, for a mail or a chat elsewhere: its details, the progress, what was finished this week, the first tasks that are blocked, late, or due this week, and the newest status update. Days always have their date. It holds only what the person sees, so the one that a guest copies has no details and no update. If the update cannot be loaded, the report is copied without it, and the app says so.
- **All projects:** "Semua proyek", from the button next to Proyek or the quick switcher. Each row shows the client, the category, how the project goes, the deadline, how many tasks are finished, and how many are late. Search finds names, clients, categories, and prefixes. A menu shows one category, once a project has one. The choices Aktif, Berisiko, Lewat tenggat, and Diarsipkan each show a count. Enter opens a project, Cmd+Enter its details. Guests do not have this page.
- **Archived projects:** leave the sidebar, the pickers, My tasks, and the choices of goals and rules. Their tasks can still be found and read, but not changed; a bar offers **Buka lagi**. The plus next to Proyek lists them, and archiving offers undo. One shared project always stays open.
- **List:** grouped, sortable, 5,000 rows virtualised, selection survives filters.
- **Board:** drag with an insertion marker, Escape cancels. The same move works from the keyboard and the context menu.
- **Grouping:** list and board by status, owner, priority, or tag; My tasks also by due date, as a list. Dropping a card in another column changes that property, and a new task started in a column gets it. A task with several tags stands under its first one, so it appears once; another column replaces that tag only, and the column without a tag removes them all.
- **Filters:** owner, tag, status, priority, due date (late, today, this week, no due date), and the fields of the project. They combine: a task has to fit all of them. Each one stands as a chip under the bar and is removed there. Deleting a tag, status, or field also takes it out of the filters.
- **Saved views:** a name for the layout, filters, sort order, and grouping of one project or of My tasks. Only the member sees them. Another layout alone changes nothing while no view is chosen. A changed view says so until it is saved, saved as another one, or put back. Search words are never saved. Deleting offers undo.
- **Calendar:** one month in whole weeks from Monday, or one week, for a project and for My tasks. A task with a start date is a bar across its days, in one lane per week. Dragging a task to another day moves all its dates by the same number of days, and dragging it to the row without dates removes them. A full day shows what fits and opens on "2 lagi" ("+2" on narrow days); the selected task is always drawn, and stays in view while the keyboard moves it. The arrow keys go on into other months. When a filter leaves the month empty, a button leads to the nearest match.
- **Timeline:** the rows of the list, folded and grouped the same way, beside their dates, by day, week, or month. A task with a start is a bar, one with only a due date a point, and those without dates wait in a line above. Dragging a bar moves all its dates, dragging an end changes that date alone, and Escape cancels. Lines lead from unfinished tasks to the ones that wait for them, and only for rows on screen. A task whose dates lie outside the visible days has a button that goes there. Everything a drag does also works from the keyboard.
- **Overview:** "Ringkasan", the first tab of a project. A project still opens as a list. A task that is blocked and late counts as blocked only. It names what is blocked, late, or due this week, the tasks per status, the open work per person with what they help with, the tasks finished in each of the last weeks, the latest changes, and the goals of this quarter that the project works towards. A task there opens in the panel, and every number opens the list with exactly those tasks.
- **Detail:** title, properties, description, subtasks, related tasks, checklist, latest handoff ("Rani ke Bima"), history, messages about it, comments. Space peeks, Enter opens.
- **Title:** changed where it stands. Enter or leaving the field saves, Escape takes it back, and a blank title changes nothing.
- **Description:** the same formats and names as a message. Enter starts a new line, Cmd+Enter or Simpan saves. An unsaved one waits in its task, and quitting saves it.
- **Due date:** the days people pick most, or any day in a calendar that works from the keyboard. It can have a time of day ("14.30"), which is shown only when someone chose one. Without one the task is late from the next day, with one as soon as the time has passed. Another day keeps the time.
- **Start date:** optional, and never after the due date. The menu of the due date leads to it.
- **Repeating:** every day, work day, week, two weeks, month, or on chosen weekdays. Finishing the task makes the next one, with moved dates and unticked steps, so nothing depends on a clock or a server. The next date is never before today, so a late task does not leave a pile behind. Undo, or opening the finished task again, removes the next one as long as nobody worked on it. Only the task that is still open repeats.
- **Statuses of a project:** added, renamed, recoloured, moved, and deleted in the project settings. Each belongs to one kind, which decides whether work counts as late or finished. The tasks of a deleted status move to one that the member chooses, and undo brings them back. The last status for new work and the last for finished work cannot be deleted. My tasks groups by kind.
- **Fields of a project:** text, number, choice, date, person, or checkbox, filled in on the panel of the task. Each can also be shown in the list and on cards. A deleted field keeps what tasks said in it, so undo brings everything back.
- **Templates:** one task, or all open tasks of a project, with steps, subtasks, tags, helpers, fields, and dates counted from the day it is used. A template of one task fills in the new-task form, one of several makes them at once with undo. They are used from the form, the quick switcher, and the project settings, where they are also renamed and deleted.
- **Subtasks:** full tasks with their own status, owner, and due date, one level deep. A new one takes the project and the owner of the whole. Deleting the whole leaves its subtasks standing, and undo joins them again. The whole can be done while subtasks are open.
- **Join and leave a whole:** "Jadikan subtugas dari…" puts a task under another one of the same project, "Lepaskan dari induk" lets it stand alone again. A task with subtasks cannot join, and says why. Both can be undone.
- **People:** one owner stays accountable, and any number of members can help ("Ikut mengerjakan"). The owner filter and My tasks include helped tasks; My tasks says whom you help. The new owner of a task stops being its helper.
- **Related tasks:** two tasks have at most one relation: related, or one blocks the other. A choice that would make tasks wait for each other in a circle is refused with the reason. A small mark names the unfinished tasks that hold one up. It does not change the status.
- **Move to another project:** the task gets the next free key there, and its subtasks move with it. A subtask moved alone becomes a task of its own. The old key goes on finding the task in the quick switcher and the task search, and never means another one. Messages, comments, relations, and drafts stay with it.
- **Duplicate:** copies title, description, tags, people, priority, due date, and unticked steps, and on request the subtasks. Status, comments, history, messages, and relations are not copied. The copy lands right after the original and is selected.
- **Steps:** one line each, changed and deleted by anyone. Enter or leaving the field saves, Escape or a blank text keeps the old one. Undo puts a deleted step back in its place. Steps change places by dragging or with Opt+Up and Opt+Down, and a run of moves is undone at once. A step can have an owner and a due date, which appear only when chosen. "Jadikan tugas" and "Jadikan subtugas" make a task of it that keeps both; undo puts the step back.
- **Comments:** changed and deleted only by their author. An edited one says so, an unsaved edit waits in its task, and undo puts a deleted one back in its place. The history does not list them. They take the reactions of messages. A reply quotes the comment it answers in one line that leads to it; when that comment is deleted, the line says so.
- **Tags:** shared by all projects, at most 24 characters, and the same name in other capitals is the same tag. Typing a name that does not exist offers to make it. A tag that no task has disappears from the lists. "Kelola tag", from the tag list and in the settings, renames, recolours, merges, and deletes tags for every task, with undo. A name belongs to one tag; a taken one is refused with the reason.
- **History:** who changed what and when, newest first, folded until someone asks. Changes of the same thing by one person within five minutes count as one, and a change that is taken back in that time leaves no trace.
- **Delete:** asks nothing and offers undo, which brings back the place in the list, the link in the chat, the inbox items, and unsent text. The key of a deleted task is never given to another.
- **Private tasks:** everyone has one project of their own, "Pribadi", at the end of the project list. Nobody else sees its tasks, in search either. They cannot be shared, given to someone, helped with, linked to tasks of others, or mention anyone, and say why. A task moves there only while no one else is part of it.
- **My tasks:** grouped by due date, also as a board or calendar, with the same sort orders as a project. It includes private tasks. Overdue is written in words, such as "Lewat 2 hari".

- **Files:** a task has files of its own, and its comments can bring some. Anyone can add and remove those of the task, with undo.

### 6.6 Inbox

Holds mentions, replies in threads you follow, tasks given to you, due and overdue tasks, comments on your tasks and documents, reactions, approvals, check-ins of goals, and missed calls, newest first. Items arise when something happens in the workspace. Direct messages stay in the sidebar.

- What concerns the same object is one row, with the newest on top and the number of others.
- Filters: all, mentions, tasks, put off.
- **Ingatkan nanti** (H) puts a row off for an hour, until tomorrow or Monday morning, or until a chosen time. It waits under **Ditunda**, comes back by itself, and can be brought back sooner.
- "Read" means seen, "cleared" means done. Clearing keeps the read state, so undo restores the item exactly.
- An item only points at its object. Reading either one anywhere marks the item as read, and the mention badge in the sidebar counts the same items, and missed calls.
- Opening shows the thread or task in the right panel, scrolled to the reply in question, without leaving the inbox.
- Clearing selects the next item, and an open panel follows. An unsent reply waits in its thread.

### 6.7 Quick switcher

- Cmd+K finds channels, people, groups, projects, tasks, files, documents, messages, and commands, in Work and in Office. Pressing it again closes it.
- Every word typed has to fit, in any order. Whole words come before beginnings, and beginnings before the middle of a word. Among equal tasks, open ones come first, then your own.
- Results are grouped by kind. The kind with the best result comes first, so Enter always takes the best one.
- The three newest messages that fit come after everything with a name. When there are more, a last row opens all of them on the search page.
- Before typing it shows the last five places and every command, so Cmd+K, Enter returns to the previous place.
- A person opens the chat with them, also a first one. A group is found by the names of its people, and a channel says when it is not joined. A task opens in the right panel.
- Escape clears the text, then closes and gives the keyboard back to where it was.

### 6.8 Search

**The search page** (Cmd+Shift+F, or Cmd+K) finds messages and thread replies, files, documents, comments on tasks, and goals, each on a side of its own with its count (Cmd+1 to 4 for the first four). Messages and files stand newest first, documents with the word in their title before the rest.

- Files are found by name and by who sent them, documents by title and text. Files that were not sent yet are not found.

- Every word typed has to fit, in any order, also in the middle of a word. A single letter only fits the beginning of one.
- Filters for the author, the place, the days (today, this week, this month, or from and to a date), and a file or a link. A filter works without words too, so it also answers "everything Rani wrote here". Comments and goals belong to no conversation, so a place hides them.
- The last searches that led somewhere are offered on the empty page and can be cleared, with undo.
- The keyboard stays in the field: Up and Down choose, Enter opens it. A reply opens its thread. Going back returns to the same results.
- An outline points out the message for three seconds, also when the inbox or a task leads to it.
- Only text people can see counts: not the marks of formats, and not deleted messages.

**Find in conversation** (Cmd+F, or the button in the header) marks the words in the open conversation and starts at the newest match.

- Enter or Up goes to an older match, Shift+Enter or Down to a newer one, and around at the end. The bar shows the position and the count.
- It covers the timeline. **Cari juga di utas** opens the search page with the same words, limited to this place.
- New messages never move the reader. The bar closes with Escape and when the conversation changes.

Text that stores an accent apart from its letter, as some file names do, is not found by the accented word.

### 6.9 Virtual office

One floor: 16 people, 24 desks, 3 meeting rooms, 1 quiet room, a pantry.

| Feature | Acceptance |
|---|---|
| Move | WASD or arrows while the map has focus; double-click walks there around obstacles |
| Camera | Follows the avatar; drag or scroll pans; pinch or Cmd +/- zooms from 0.5 to 2 |
| Proximity | A ring marks who would hear you, with their names in the bottom bar |
| Rooms | Open rooms can be entered. A meeting room in use is shut and offers **Ketuk**; people inside answer, and the door stays open until the guest has left |
| Room panel | Who is inside, the way in, and the channel of the room if it has one |
| People | **Sapa** waves at one person or at everyone near. People who are open to talk or in conversation wave back; those who are focusing or away do not have to. The person panel also offers a message, **Datangi**, and their tasks |
| Return | H goes back to your desk |
| Minimap | Drawn from the same floor and positions as the map, so the two never disagree. Click or drag moves the camera; M hides it |
| List view | **Daftar** offers every action of the map except free walking, and is the accessible path. Up and Down move between rows |

Entering a meeting room is joining its call, as described in 6.17. Speaking is simulated: in a meeting, people speak in turn while the current member is with them. That repaints once per turn, every few seconds. Otherwise the office requests no frames while nothing moves, and while hidden it draws nothing and everyone stands still.

### 6.10 Settings

A page of its own, reached from the gear, Cmd+, or Cmd+K. Every change applies at once; there is no save button.

| Section | Contents |
|---|---|
| Profile | A photo, name, role, team, phone, email, time zone, and the character shown in the office, and everywhere else for whoever has no photo |
| Status | Availability, and a status message with four suggestions that ends after 30 minutes, an hour, today, at a chosen time, or when removed |
| Appearance | Light, dark, or system; eight colour schemes and one of your own; coloured buttons; four text sizes |
| Notifications | What may ask for attention, the bell, do not disturb now or every week, keywords, and the conversations with a level of their own |
| Teams | Names and members of the teams that can be mentioned |
| Emoji | Emoji of the company: add, delete |
| Tags | Names, colours, merging, and deleting, for all tasks |
| System | Language, time format, what opens first, what Enter does, whether the application opens with the computer, new versions, motion, answers of sample colleagues, restore defaults with undo, where the data is, export, import, back to the sample |
| Shortcuts | The shortcuts of chat, tasks, the inbox, and the office |

- A scheme of your own takes two colours, an accent and a window colour. Only their hue and strength are used; lightness is set so that text keeps its contrast. An accent too close to the red of warnings moves to the nearest hue that is not.
- A conversation tells about everything, mentions only, or nothing. Muting for a time ends by itself.
- An emptied name returns to the last one when the field loses the keyboard.
- **Photo:** "Ganti foto…" asks for a still PNG, JPEG, or WebP of at most 25 MB and 50 megapixels, and one can be dropped on the profile as well. A dialog then places it in the shape of the portrait: drag it, or use the arrow keys, and change its size with the slider or + and -. "Hapus foto" offers undo until there is a newer photo. A photo stands in for the face of the character everywhere except in the office and on a camera that is on. Like the name, it counts for the open workspace, and a workspace made or joined later starts with it.
- Undoing a restore is offered until the next change, so it never takes back something newer.
- Every set of options is one Tab stop; the arrow keys choose.
- Appearance, notification dots, and system settings belong to this Mac. Profile, status, muting, stars, sections, pins, and saved messages belong to the workspace. Both stay after quitting (6.22).
- While nobody works in the main window, the system tells of the same news, calls, and reminders: who, and one line of the words. Choosing it leads there. The same settings hold for it. macOS shows it only for a packaged app; `scripts/mac_app.sh` makes one, with `--release` for other people.
- **Closing the main window does not end the application** while someone is signed in: news, reminders, calls, and sending go on. macOS hides everything, and the icon in the Dock brings it back. On Windows and Linux the window is minimized to the taskbar; on Windows, closing it from there ends the application. **Keluar dari inupm** in the menu of one's own portrait, or Cmd+Q, always ends it. After that nothing arrives until the next start.
- **Opening with the computer:** "Buka saat komputer menyala" in Settings > System, off until someone wants it. The application then opens at sign-in without coming forward: behind its icon in the Dock on macOS, minimized in the taskbar elsewhere, where the window may show for a moment. Desktops that cannot minimize show it. Until someone turns to it, nothing counts as read, and extra windows wait. The switch shows what the system says, so it follows a change in Task Manager or in the settings of a Linux desktop. macOS does not tell when its own switch, under "Login Items", is off. An app that was never moved out of its download on macOS asks to be moved first. After a move, the next start from the new place mends the entry. Restoring the defaults leaves it alone.
- **New versions:** a released app looks for one at GitHub a minute after the start and every six hours, and at once when the server says that the app is too old. It comes in the background and must carry the signature of the key that the app was built with, a higher build number, and the same server. A notice offers "Mulai ulang"; otherwise the new version takes its place when the app closes. Settings > System > Tentang says how it stands and has "Periksa sekarang". Where the app may not replace itself, it offers the page of the releases instead. Nothing goes to GitHub but the request itself. There is no switch against it.
- How much waits stands on the icon in the Dock, as in the title of the window: the rows of the inbox, and each direct message or group with something new. With only mentions wanted, those conversations do not count. It follows the same settings and is empty during do not disturb. On Windows and Linux the title has it, and the taskbar marks the window.

### 6.11 Presence

States: open to talk, focusing, in conversation, away, offline.

People set their own state. The product has no idle timer, activity history, or "last active" time. This is a product rule, because presence in a company tool can easily become surveillance.

Attendance, "Absensi", is the one exception, and only what people say themselves. It exists in a workspace on a server.

- People check in, take a break, work outside the office, and check out with a click each. Nothing follows what they do, and it does not change their state above.
- The time is that of the server, so all of it needs a connection.
- Everyone sees their own days month by month, this month and up to twelve before it: from when to when, how much work, and how much break. A missing check-out is said, and time after the last click does not count.
- Each month has its sum, and **Salin rekap** copies it as a table for a spreadsheet. Nobody can copy that of someone else.
- Owners and admins see everybody, but only today. The page says this to everyone.
- Guests do not have the page.

### 6.12 Goals

"Target", reached from the sidebar, Cmd+K, and the overview of a project. One page per quarter.

- A goal has one owner and at least one result. A result is a number that goes from one value to another, up or down, or the share of the linked tasks that are finished. Every result weighs the same in the percentage.
- People choose the status in a check-in: on track, at risk, or behind. Nothing computes it, and a new goal has none.
- A check-in holds the status, a note, and the numbers that moved. Numbers change only there, so the history always explains them. Everyone deletes only their own check-ins, and the values go back with them.
- Goals link to projects and to tasks. Private projects and tasks cannot be linked, because they would count for one person only.
- Creating, changing, linking, and deleting offer undo.
- Titles, units, and notes end at their limits while someone types, and the form says how long they may be.
- All of it also works in a workspace on a server, for everybody but guests. Guests find no goals anywhere: not in the sidebar, Cmd+K, the search page, or the shortcuts. Someone who becomes a guest leaves the page.
- While a form or a check-in is open, it follows what others change, field by field. What someone typed or chose stays, and saving changes only that. If the goal is deleted meanwhile, the words stay there to copy.
- What the server refuses gives the typed title or note back, and says why.
- Missing on a server: nothing marks a goal or a check-in that still waits for the connection.

### 6.13 Approval requests

"Persetujuan", asked from a task, from a message, or on its own page.

- Four types: leave with its first and last day, a purchase with an amount in rupiah, a document, and anything else. All take a note.
- Leave is annual leave, sick leave, a permit, or unpaid leave. Only Monday to Friday count, without the holidays that managers of a company on a server enter in the settings. Everyone has 12 days of annual leave a year unless a manager gives someone another number, from which requests that still wait are taken too. A leave counts for the year in which it starts. The form says how many days are left.
- Nobody can have two leaves on one day. An approver sees which projects are due during the leave or up to three days after it, if that person still has work there.
- The page shows who is away in the next 30 days. Colleagues see the dates of approved leave, never the type or the reason, and the form says so. Guests see nothing of it.
- One or several people approve, all at once or one after the other. One no declines the request, and a no needs a reason. Nobody answers before their turn, and nobody asks themselves.
- The card in the chat, the section in the task, and the page read the same request, so all show the same state.
- The page lists what waits for you, what you asked for, and what you answered. The sidebar counts what waits for you.
- Whoever asked can withdraw a request while it waits. Sending, answering, and withdrawing offer undo.
- Up to 10 files can go with a request. Only whoever asked and the approvers can open them, and they stay as they were sent.
- A private task cannot ask for approval, because nobody else sees it.
- All of it also works in a workspace on a server, where only whoever asked and the approvers can read a request, not even the owner of the workspace. Only the dates of approved leave are for everyone but guests. Everybody else in the chat sees a card that says "Permintaan persetujuan" and nothing about it: it opens nothing, and threads, pins, saved messages, and notices say the same words.
- On a server an answer counts when the server takes it. A request that somebody answered can no longer be undone, and what the server refuses gives the typed words back.
- A server brings every request that still waits, those of the last 365 days, and every leave that can still count for this year.

### 6.14 Sides of a channel

Under the name of a channel stand **Pesan, File, Dokumen, Tugas**. Direct and group chats have only the first two. A project has **Tugas, File, Dokumen**.

- Each channel remembers its side, also after a restart. Anything that leads to a message shows the messages again.
- **File** lists every file of the conversation, or of the project with its tasks and channels: search by name or sender, one kind at a time, who, when, and from where. The end of each row leads there.
- **Tugas** shows the tasks of the project the channel is linked to, and those its messages are about, with the filters and layouts of My tasks.
- A channel is linked to a project in its details. A new task in the channel starts in that project, and the project lists the files of the channel. A private project cannot be linked.
- Unread messages count as read only on the side Pesan.

### 6.15 Documents

- A document belongs to a channel or a project. Whoever may read there can read it, members of the channel can write. The documents of a linked project show in the channel too, with their origin.
- It opens for reading: headings, lists, checkboxes, quotes, code, and names and task keys as live chips. A box can be ticked without editing.
- **Edit** shows the text with its marks: `#` for a heading, `- [ ]` for a checkbox, `>` for a quote, and those of messages. A new line goes on with the list. Everything is saved while typing and when leaving. A new document without any words does not stay.
- **History:** one person's changes in one sitting are one version. An older one can be read in place and brought back, which makes a new version. Undo takes that back and keeps what was written after it.
- **Comments** are about one line or the whole page, can be answered, resolved, reopened, and deleted with undo. When the line changes, the comment keeps the words it was about.
- **Make a task** from a line opens the usual form. The line then names the task; undo removes both.
- **Share** posts a card into a conversation, with a note. People outside a private channel see the title and that they cannot open it. Deleting offers undo.
- Not possible yet: seeing each other write letter by letter, tables, and pictures inside a document.

**In a workspace on a server** all of this works too:

- **Two people can write at once.** Everything goes out two seconds after the last key, and when leaving. What others wrote comes into the open text without moving the cursor, and waits while a letter is being composed. Changes in different places all stay. In the same place the later one counts, and what it replaced is in the version before. Undo takes back only one's own words.
- The line under the title says "Tersimpan" only once the server has it, and otherwise that it waits for a connection or was not sent.
- Someone who cannot open a shared document does not see its title either. The card says "Dokumen yang tidak bisa Anda lihat" and opens nothing. A document of a private project is not shared.
- If a document is deleted or closed to someone who is writing in it, the page says so, and a notice keeps the words that were not saved yet to copy. The same happens to words that the server refuses.
- Older versions are loaded when the history is open, and more of them on request. Without a connection the panel says so.
- A text that is longer than a document may be stays in the field, with a line that says so, and is not sent.
- Not there yet: the notes of a call (6.17).

### 6.16 Notices, people, and answers

- A notice at the top right of the window tells about news that is not on screen, with **Buka** and, for words, **Balas**. More than two at once become one; in a workspace on a server that is more than three, or more than one right after the connection was gone. A sound of its own rings unless the settings say no, and the window title carries the number of what waits.
- **Jangan ganggu** holds notices back for 30 minutes, an hour, until tomorrow, or on chosen days and hours. The inbox goes on filling, and one notice tells about it at the end. A moon on the portrait, in the profile, and in the office shows it, and a chat with that person says so above the composer. On a server the others see only that, and not until when.
- A keyword counts as a mention.
- The profile opens from a face or a name in chat, tasks, comments, and the office. It shows how to reach someone, their local time, and their tasks.
- There is no server, so after a message, reply, comment, request, or assignment of the user one sample colleague types and answers. The settings turn it off.

### 6.17 Calls

In a workspace on this computer alone calls are only played: no camera is opened, no microphone is used, nothing of a screen is recorded, and the page of a call says so in one line. In a workspace on a server they are real, see the end of this section.

- **Start:** a phone in the header of a conversation, **Panggil** in a profile, a meeting room of the office, or Cmd+K. A direct chat rings the other person. A channel or group gets a quick talk ("Obrolan cepat") that others may join; the header then offers **Ikut** with the number of people.
- **One rule for calls and rooms:** whoever sits in a meeting room is in its call. A talk of a channel with a room of its own takes place there. Walking into a room joins, walking out leaves, and joining a call that has a room puts the character there. Nobody is in two calls.
- **Without a connection** nobody is in a call: losing it ends the call of the user and whatever rings, and one notice says why. A call among others goes on without the user. The way into calls and meetings returns with the connection.
- **Ringing:** a call that nobody answers ends by itself. An incoming call is a notice with **Jawab** and **Tolak** that stays while it rings. A sample colleague calls only after the user asked to be called back.
- **While it runs:** a bar in the title bar shows who, where, and how long, with mute and leave, on every page and in the office. The page of the call has a tile for each person, and mute, camera, raised hand, reactions, and a placeholder for a shared screen as states.
- The chat of a call is the thread of its line in the conversation. Notes are a document of the conversation, and tasks from the call are named in its line.
- **Afterwards:** the line says how long it took and who was there, with **Panggil lagi**. An unanswered call also offers to ask for a call back.
- Status becomes "Sedang mengobrol" during a call, and returns to what it was.

**In a workspace on a server**, if the server offers calls. Proven with real devices only on macOS, not yet on Windows 10 and 11 and on Linux (X11 and Wayland):

- Sound, cameras, and one shared screen are real, for up to 25 people. The server decides who is in a call, so the page opens at once, says "Menghubungkan…" with **Batalkan**, and goes away with one sentence if the call cannot begin.
- The microphone is on from the start, the camera is off. macOS asks for each permission when it is first needed; Windows has a switch for it in its settings, and Linux asks for nothing. One that was refused is named on the page, with the place in the system settings that allows it, and the call goes on without it.
- Cameras fill their tiles. A shared screen of someone else is large, with everyone else in one row below. Only pictures on the screen are received, and none while the window or the page is hidden.
- What to share is asked by the system on macOS and Wayland. On Windows and X11 the app shows a list of screens and windows. If the chosen one is gone by then, nothing is shared, and the page says so.
- Limits of the systems: on X11 a shared screen has no pointer, Windows 10 draws a yellow frame around what is shared, and on Linux a camera that only the portal offers is not listed.
- A menu beside the controls chooses the microphone, the speaker, and the camera. This device remembers it.
- A direct call rings for 30 seconds, and only in an application that runs. Whoever missed it finds it in the inbox, and reads it by opening the conversation. A declined call is no news.
- Leaving never ends the call of a channel or a group for the others. A direct call ends with either of the two.
- A person is in a call with one device. Joining with another one takes it over there, and the first one says so.
- Losing the server does not end a call. Losing the call itself shows that it reconnects, on the page and in the title bar. If that fails, a notice offers **Sambungkan lagi**. Signing out or opening another workspace leaves the call.
- The call of a planned meeting (6.18) never rings, and does not end when only one of two is left. It is kept apart from the call of its conversation, and both can run at once.
- Not there yet: notes and rooms of a call, and a status that says that someone is in a call.

### 6.18 Planned meetings

- **Rapat** is planned in a conversation, from the phone in its header, its details, or Cmd+K: title, time, length, people, a room of the office, and a note. Only members of the conversation can be asked. A taken room is marked and refused.
- The conversation gets a line about it, and its details list what comes next.
- The calendar of My tasks shows the meetings of the user below the tasks of a day. They are no tasks: they cannot be dragged, and filters leave them alone.
- Ten minutes before, a notice offers **Ikut rapat**, by the clock of the company. During do not disturb it waits. It leaves when the meeting is moved, cancelled, or joined; one that was missed stays, without the way in. From then on the meeting can be joined, and joining is a call like any other.
- Whoever planned a meeting can change or cancel it, both with undo, until it is over. Once they are deactivated or left the conversation, whoever manages the channel or the members does it instead. The line of a cancelled meeting names nobody.

**In a workspace on a server:**

- Everyone in the conversation sees the meeting, its line, and each change of it. Planning, changing, and cancelling work without a connection and are sent later.
- Owners and admins set up the rooms of the company in **Pengaturan → Ruang rapat**: add, rename, delete with undo. Once there is one, the form offers them. A taken room is marked and refused, also when the meeting in it is out of sight; nobody learns more about that one than its time.
- **Ikut rapat** opens the page of the call at once and asks the server for a seat. If it is full, or not open, over, or cancelled, one sentence says so. **Sambungkan lagi** leads back to the same meeting.
- The reminder comes from the application, also while its window is closed or minimized (6.10). After quitting nothing arrives.
- Where the server offers no calls, or the application cannot call on that system, everything about planning stays, and nothing offers a way in. The header then has a calendar in place of the phone.

### 6.19 Automation

- **Otomatisasi** lists rules by place: a channel or a project. It opens from the menu of the workspace, the details of a channel, the settings of a project, or Cmd+K.
- A rule is one sentence: "Ketika … kalau … maka …". In a project it starts when a task is made, reaches a status, is late, or gets a tag. In a channel it starts when a message contains words or someone joins. Both can start at a time on chosen days, by the clock of the company.
- It can post a message, make a task, assign, change the status, add a tag, ask for approval, or tell someone. A text may hold the task, its owner, the place, or the person.
- Four recipes fill the form. **Coba dulu** shows what would happen with a real task or message and changes nothing.
- A rule acts under its own name: messages, lines in a channel, and the history of a task say which rule it was. Its panel lists every run and why a step did not work.
- A rule never hears itself. A chain of rules ends after three, and forty runs at once are the limit; the history then says that it was stopped.
- Switching off keeps a rule and its history. Deleting has undo. Undoing what started a rule does not undo what the rule did.
- In a workspace on this computer alone, rules run while the application is open and only in the open workspace.

**In a workspace on a server:**

- The server runs the rules, also while no application is open. Everybody but guests may make and change them, except in a private project. A guest sees no page of rules, but can read the rule behind a message in one of their channels.
- **A rule runs as whoever saved it last**, with their access. The panel says as whom. The form says so before somebody saves the rule of a colleague, and saving it without a change is enough to take it over.
- A rule rests when that person left, became a guest, or can no longer open its place, and while the place is archived. The list and the panel say why, and **Jalankan sebagai saya** takes it over, unless the place is archived.
- **Coba dulu** uses the access of whoever tries. It says so if the rule runs as somebody else.
- The panel loads what a rule did when it opens, and again after each run. A place, a task, or a message that the reader cannot open is not named.
- While a form is open it follows what others change, part by part. What someone changed themselves stays, and a line says so if a colleague changed the same part. If the rule is deleted or its place closes meanwhile, the words stay there to copy. What someone saved without a connection is put together with the changes of others in the same way.
- Words end at their limits while someone types. What the server refuses gives the words back and says why.
- Missing on a server: messages by apps (6.20) and the virtual office, so no rule can use them. If the runs cannot be loaded, the application tries again by itself and offers no button for it.

### 6.20 Apps

- **Aplikasi** offers Google Calendar, Google Drive, GitHub, and a webhook as examples. All say "Contoh, belum tersambung", and nothing leaves this computer.
- An added app belongs to one channel. **Kirim contoh** posts a sample message there. Apps and rules have a square tile with a sign instead of a face, and a word beside their name.
- Nobody can edit what an app or a rule said. Whoever may set up rules can delete what a rule said where they may post, and owners and admins what an app said.

**In a workspace on a server:**

- **Aplikasi** offers only GitHub, and only to owners and admins. There are no examples.
- An owner or admin connects a repository to one channel that they can write in. The page shows what has to be entered at GitHub, and says by itself when GitHub answered for the first time.
- Each push to a branch then shows as a quiet line: who pushed, how many commits, the branch, the repository, and the last commit, with **Buka di GitHub**. It is not unread, makes no notice, is not found by the search, and cannot be deleted.
- The names come from GitHub and are not linked to members.
- **Ganti secret** ends the old secret, and **Lepas** the connection. Both ask first, and both show in the history of the workspace. A connection goes on when whoever made it leaves.
- A connection to a channel that the reader cannot open names neither the channel nor the repository, and can only be removed.
- Missing: pull requests, issues, GitHub Enterprise on its own address, a link between commits and tasks, and all other services.

### 6.21 Accounts, roles, and workspaces

All of it is an interface on mock data.

- **Menu of the workspace**, at the top of the sidebar: other workspaces, a new one, invitations, members and roles, automation, apps, and signing out.
- **Switching** replaces everything in the window. Panels, dialogs, extra windows, and the way back close; drafts stay with their workspace. The second sample workspace shows what a guest sees.
- **A new workspace** takes three steps: name, people, first channel and project. Escape goes back a step.
- **One way in**, for signing up and signing in, without a password. It covers the window at the first start, when the saved data cannot be read, and after signing out: an address, proved by a code of six digits or by Google, and then whatever the address leads to.
  - *It has workspaces or invitations:* choose one. The workspace open last comes first. With exactly one workspace and no invitation this step does not show.
  - *It has one invitation and no workspace:* name and look, then join. **Pilihan lain** leads to the choice.
  - *Nobody knows it:* name and look, then the steps of a new workspace.
- **Code.** It can be typed or pasted, also from within a sentence. A wrong one empties the field, and five wrong ones void it. Another code can be asked for after 30 seconds, which count down on the button. Going back and forth neither shortens that nor forgives a mistake. Without a connection nothing is sent or checked, and what was typed stays.
- **Photo.** The step with the name and look also offers a photo. It is optional, and whoever invited someone sees it once they have joined.
- **Google.** **Lanjutkan dengan Google** below the email part does the same for new and known people. The card then says to go on in the browser, and waits without a countdown; **Batal** or Escape returns to the email, with what was typed. An answer that comes after that, or to an earlier question, lets nobody in. Someone who cancelled there, a refusal, or a missing connection returns to the email with a sentence. An address is one account however it was proved. For someone new the name that Google knows is filled in and selected; whoever has a name here keeps it. The way back from the next step is the email, because there is no code.
- **What the server must do for Google:** the authorization code flow with PKCE and a fresh `state`, in the browser of the system and never in an embedded one. It links an account by the stable id of Google (`sub`), and by address only if Google says that the address is verified (`email_verified`).
- **Back.** Escape or the button on the left goes one step back, and nothing that was typed is lost. Only the last step stores anything, so whoever quits before begins at the email again. Declining an invitation can be undone until then.
- **Accounts** on one computer see nothing of each other. A workspace belongs to the address that made or joined it, and that address stays when the profile changes. Signing in again opens the page where that account was in this workspace; panels, filters, and search words do not return, because others may sign in between.
- **Joining** adds a member to the workspace of the inviter, with an entry in Riwayat pengelolaan. Without a server nothing can be shared, so the new account gets a copy of its own: the name, the people, their role, and one empty channel. Someone who is deactivated no longer finds it. Later changes in one do not reach the other.
- **For the demo**, a quiet note below the card offers one address for each way. It says that `000000` is wrong, `111111` has expired, and any other six digits are right. While Google is asked, the note offers the same three addresses as its answer, and that someone cancelled. No browser opens. If the simulated connection was cut before signing out, the note can bring it back.
- **Not yet:** links that open the application, a real connection to Google, signing in with Microsoft, and terms.
- **Devices**, in the settings, on a server only: where the account is signed in, with the name of the computer, its system, and the day of signing in. Every other device can be signed out from there, after a question that says that what is stored on it stays. Nobody sees when a device was last used.
- **A server can be closed** to new workspaces. Then only owners make one, everybody else sees no way to it, and someone without an invitation is told to ask for one.
- **Roles:** Pemilik, Admin, Anggota, Tamu. The page lists what each may do, from the same rules that the application follows. A guest sees only the channels they are in and their projects, makes no channel or rule, changes no team or emoji, and brings nobody along. The last owner stays one.
- **Members:** search, change a role, deactivate, and bring back, with undo. Someone who left keeps their name on what they wrote and did.
- **Invitations** by email wait until someone answers or withdraws them, for a role and, for a guest, a channel. A link can be switched off and replaced. No email is sent.
- **Riwayat pengelolaan** lists who changed members, invitations, rules, and apps. Owners and admins see it.
- **On a server** it lists members, invitations, rules, and who made the workspace. Entries stay for a year, and the first ones are from when the server got this version. Older entries come page by page. The page asks again every 30 seconds while it is open, and soon after a change. A rule in a place that the reader cannot open is called a private rule.

### 6.22 Data on this computer

- **What stays:** the workspaces of every account with everything in them, who is signed in, preferences, the size, place, and screen of the window, the open page, the two sides, the sidebar with its folded sections, chat tabs, and the section of the settings. The history of visited places and undo do not return. The right panel returns with its subject, if that is still there and the page beside it returned too; the details of a conversation only next to it. One that was closed stays closed, and a room or a call does not return. The page stays the one of Work; whether the office opens first is a setting.
- **Extra windows:** up to eight windows for a conversation, a task, or a document return with their size, place, and screen, behind the main window, which keeps the keyboard, and with the right panel that stood beside their subject. One that was closed before does not return, nor one for something that is gone or hidden, nor a call. A window that nobody could reach opens near the middle, and one in full screen returns as a normal window. Nothing in a window that came back counts as read until someone turns to it, and the sidebar goes on announcing it. Each keeps the side it shows, and the filters, choices, and scroll positions of its sides, apart from the main window. Signing out and switching the workspace close them for good.
- **Photos of people** are kept as a square of 256 pixels in the data of the workspace, so exporting and importing carry them along. Neither the original nor anything it says about the camera or the place is kept. What can be seen through becomes white. A file that was cut off is refused. A photo of more than a megapixel, which only an import can hold, is not decoded, and the character stands in for it.
- **Filters:** each task page keeps its layout, filter, search words, order, grouping, and chosen view. What names a deleted tag, state, field, person, or project drops only that part. The search page keeps its tab, words, and filters, and the inbox its tab.
- **Other pages:** the files and documents of a project or beside a conversation keep their search words, and the files their kind. The channel browser keeps its part and words, the member page its side and words, the rules their place, and the goals their quarter unless it is the current one. Task pages keep their folded groups. A place or group that is gone is dropped. This holds for the 30 places visited last. The commands and buttons that open the rules or the members still show all rules and the people.
- **Scroll positions:** the 30 places visited last return to where they were. A conversation returns to the message at the top, by its number, and new messages do not move it; one that was at its end shows the end. Lists, boards, documents, and pages return to the same row, card, goal, or paragraph. A list whose rows have one height returns to the exact pixel, already in its first frame. If that is gone, the page starts as usual. Panels, the window of a task, and the comments and versions beside a document return to the same distance, or to the end if they are shorter now; a thread that was at its end shows the end, and another subject in the panel starts at its top. The sides of a conversation and the overview of a project return as well. The calendar returns to its month or week and the timeline to its days and zoom. If today was among them and the application opens on a later day, they open around the new today instead.
- **When:** one second after a change, outside the main thread, and once more on quit. While nothing changes, nothing runs. A file is written next to the old one and then takes its place, and one previous version stays.
- **Where:** `~/Library/Application Support/inupm`. Pasted pictures become files in the folder `files` there. Every other attachment stays a path. Each start removes, in the background, pasted files that are older than 30 days and that neither the data nor any copy in the folder names. If anything there cannot be read or is unknown, all of them stay.
- **Damage:** a file that is cut off, changed, or from a later version is never overwritten. It gets a name of its own, the previous version or the sample opens instead, and a notice says so once. Starting the application again brings forward the one that is open; on Wayland the desktop may only mark it in the taskbar. If that one does not answer within five seconds, a second one opens, says so, and saves nothing.
- **Time:** the mock clock starts at Friday 8 January 2027, 10.24, with the sample, and from then on goes forward with real time, also while the application is closed or the computer sleeps. Three hours away are three hours in the workspace. It never goes back, and it goes forward at most a year at once, because more comes from a wrong clock of the computer. All accounts share it, so restoring the sample turns it back only when no other account has a workspace here.
- **What became due meanwhile:** at the start, scheduled messages go out in their order and one notice says how many. Snoozed news return, and do not disturb, muting, and statuses end when they should. A rule for a time of day runs once, however many days have passed. A meeting that is over is not announced. Your own call ends when the application does; a call among others ends after two hours without it. While the computer sleeps, a call that rings ends, and so does any call after two hours.
- **Settings > System > Data** shows the folder, and offers an export, an import, and the way back to the sample. An export is one file with the workspaces of every account and the pasted pictures. After a question, an import replaces everything, and the sample replaces only what the sample account has. Whoever is signed in stays so if the new data knows them. They cannot be undone, so the data before stays as a copy in the folder, which can be imported.

### 6.23 Sales

"Sales", reached from the sidebar and Cmd+K. It exists in a workspace on a server.

- A deal has a client, the work, a value in rupiah, someone in charge, and one of five stages: lead, proposal, negotiation, won, and lost.
- The top of the page says the value of the open pipeline, the value won, the win rate, and how many deals are open. The win rate is won deals as a share of all that were won or lost.
- Below is the value of each stage. A click on one lists only its deals.
- A deal can also have a target date. The row says it, in the color of a mistake once it has passed and the deal is still open. The list shows the newest deals first, or the nearest target dates.
- A deal can also have a contact and a project, which opens from the menu of the row. Somebody who cannot open the project does not see its name.
- A search above the list finds the words of a deal, its client, its contact, its project, and who is in charge.
- "Contacts" beside "Deals" lists whom the company speaks to: a name, the client, a job, a phone number, and an email address, and how many deals they have. A search finds all of it. The menu of a row copies the phone number and the email address.
- While somebody writes a deal down, the form offers contacts that fit what was typed, and those of the client before that. A name that nobody knows becomes a new contact, and the form says so.
- The stage changes from the row. Deleting a deal or a contact asks nothing and offers undo.
- Owners and admins see and change all deals and contacts, and choose which members do as well. Nobody else finds the page, and a guest cannot be chosen.
- Sales needs a connection, and nothing of it is kept on the computer.

## 7. Keyboard

| Action | Key |
|---|---|
| Quick switcher | Cmd+K |
| Search messages | Cmd+Shift+F |
| Find in the open conversation | Cmd+F |
| New chat | Cmd+N |
| Open the latest news | Cmd+Shift+I |
| Do not disturb for an hour, or end it | Cmd+Shift+M |
| Answer a call, or go to the one that runs | Cmd+Shift+J |
| In a call, from anywhere: mute, leave or decline | Cmd+Shift+Y, Cmd+Shift+E |
| On the page of a call: mute, camera, raise a hand | M, V, H |
| Messages, files, documents, and tasks of the open page | Cmd+1, 2, 3, 4 |
| Attach files, from a composer | Cmd+Shift+A |
| In a list of files: open, go to where it was sent | Enter, Cmd+Enter |
| In the viewer: other picture, open, show in folder, copy, go to the message | Left and Right, O, R, Cmd+C, M |
| In a list of documents: open, new | Enter, Cmd+Enter |
| In a document: choose a line, tick it, comment, make a task, open what it names | Up and Down, Space, C, T, O |
| In a document: edit, share, version history | E, S, H |
| While writing a document: heading, checkbox, done | Cmd+Shift+H, Cmd+Shift+K, Escape |
| Browse channels | Cmd+Shift+L |
| Followed threads | Cmd+Shift+T |
| Menu of a sidebar row | Shift+F10 |
| On a sidebar row, or in the quick switcher: open beside | Cmd+Enter |
| On a sidebar row or the heading of an own section: move | Opt+Shift+Up, Opt+Shift+Down |
| List only unread conversations | Cmd+Shift+U |
| Close a side or an extra window | Cmd+W |
| Browsing channels: choose, open, join | Up and Down, Enter, Cmd+Enter |
| Settings | Cmd+, |
| Back / forward | Cmd+[ / Cmd+] |
| Previous / next conversation | Opt+Up / Opt+Down |
| Switch Work and Office | Cmd+Shift+O |
| Toggle sidebar | Cmd+\ |
| Close panel | Escape |
| In the office: walk | WASD or arrows |
| In the office: wave, knock, go to your desk | E, K, H |
| In the office: minimap, map or list | M, L |
| New task | C |
| On a message: thread, make task, attach to task | T, K, A |
| On a message: ask for approval | Y |
| On a message: pin, save, forward | P, S, F |
| On a message: mark as unread from here | U |
| On your message: edit, delete | E, Backspace |
| Edit your last message, from an empty composer | Up |
| Commands, at the start of a message | / |
| Bold, italic, strikethrough, code | Cmd+B, Cmd+I, Cmd+Shift+X, Cmd+E |
| On a task: status, assignee, priority, due date | S, A, P, D |
| On a task: how often it repeats | Shift+D |
| On a task: tags | T |
| On a task: people who help | H |
| On a task: move to a project, link with another | M, R |
| On a task: make it a subtask, or leave the whole | I |
| On a task: duplicate, duplicate with subtasks | Cmd+D, Cmd+Shift+D |
| On a task: share, ask for approval, delete | F, Y, Backspace |
| On a step or your comment: edit, delete | E, Backspace |
| On a step: move, owner, due date | Opt+Up and Opt+Down, A, D |
| On a comment: reply | R |
| Edit your last comment, from an empty comment field | Up |
| In the task panel: description | E |
| In the date picker: day, week, month, choose | Left and Right, Up and Down, Page Up and Page Down, Enter |
| On a task: peek, open | Space, Enter |
| Move the selection | Arrow keys |
| Move a card on the board | Shift+arrow keys |
| Choose a saved view | V |
| In the project settings: move a status | Opt+Up and Opt+Down |
| In the task calendar: move the dates by a day or a week | Shift+Left and Right, Shift+Up and Down |
| In the task calendar: previous and next month or week | Page Up, Page Down |
| In the task calendar: by month or by week | W |
| In the timeline: go along the days, zoom | Left and Right, + and - |
| In the timeline: move a task by a day | Shift+Left and Right |
| In the timeline: move the due date, the start | Opt+Left and Right, Opt+Shift+Left and Right |
| Find a task | Cmd+F |
| In the inbox: peek, open, go to the source | Space, Enter, Cmd+Enter |
| In the inbox: clear, read or unread | E, U |
| In the inbox: remind later, or bring back | H |
| In the inbox: undo clearing | Cmd+Z |
| In goals: previous and next quarter | Left, Right |
| In goals: new, edit, check in, delete | C, E, U, Backspace |
| In approvals: approve, decline | A, D |
| In approvals: new request, withdraw | C, Backspace |
| In goals and approvals: peek, open | Space, Enter |
| In automation: peek, open, new, edit, delete | Space, Enter, C, E, Backspace |
| While signing in or making a workspace: next step, step back | Enter, Escape |
| In saved messages: go to the message, remove, undo | Enter, E, Cmd+Z |
| In drafts: go on writing, delete, undo | Enter, Backspace, Cmd+Z |
| On a scheduled message: edit, send now, change the time, cancel | Enter, Cmd+Enter, D, Backspace |
| In followed threads: open, reply here, mark as read, unfollow, undo | Enter, R, U, Backspace, Cmd+Z |
| In the emoji panel: move, pick, close | Arrow keys, Enter, Escape |
| While placing a photo: move, further, larger and smaller, use | Arrow keys, Shift+arrow keys, + and -, Enter |
| In the inbox: change the filter | Left, Right |

Single-letter keys work only in their own key context and never while typing.

## 8. Performance targets

Targets, not measurements. Record results on the M1 Pro in a release build without the driver feature.

| Measure | Target |
|---|---|
| Frame while scrolling chat or walking | 8.3 ms p95 |
| Idle | near 0% CPU, no repeating frames |
| Memory with the full mock set | under 250 MB |
| First office frame after switching | 100 ms |
| Office stress scene | 100 avatars, 30 moving |

Measured on 24 December 2026, after the settings page, with `cargo run --release --features perf` on an M1 Pro at 120 Hz. Ranges cover the p95 of the last four runs of 300 frames each, with other programs running.

| Measure | CPU work per frame | Time between frames |
|---|---|---|
| Scrolling 10,000 messages | 3.1 to 3.2 ms | 10.1 to 12.5 ms |
| Scrolling 5,000 tasks, list | 2.7 to 3.0 ms | 8.4 to 10.2 ms |
| Scrolling 5,000 tasks, board | 3.1 to 3.6 ms | 8.3 to 9.3 ms |
| Typing in the quick switcher, 5,000 tasks | 6.5 to 6.7 ms | 8.4 to 9.0 ms |
| Walking among 100 people | 3.7 to 5.0 ms | 8.4 to 8.5 ms |

| Measure | Result |
|---|---|
| First office frame | 17 to 18 ms, including drawing the furniture |
| Peak memory (resident) | 142 MB |
| Idle | Board: 0 frames once the scrollbar has faded. Chat: also the caret, which rests after 10 seconds |

Measured again after message search, over three runs (p95). The quick switcher now also looks through 10,000 messages for every letter.

| Measure | CPU work per frame | Time between frames |
|---|---|---|
| Scrolling 10,000 messages | 3.1 to 3.8 ms | 8.4 ms |
| Typing in the quick switcher | 8.1 to 8.7 ms | 8.7 to 10.2 ms |
| Typing on the search page | 3.7 to 4.4 ms | 8.4 to 12.1 ms |

After arranging the sidebar (p95). Ranges cover six runs with other programs running, the time between frames two of them.

| Measure | CPU work per frame | Time between frames |
|---|---|---|
| Scrolling 10,000 messages | 3.3 to 3.7 ms | 8.4 ms |
| Scrolling 5,000 tasks, list | 2.7 to 3.6 ms | 8.4 to 9.8 ms |
| Scrolling 5,000 tasks, board | 3.3 to 3.7 ms | 8.3 to 9.0 ms |
| Typing in the quick switcher | 8.3 to 10.1 ms | 8.9 to 11.2 ms |
| Typing on the search page | 4.0 to 4.6 ms | 8.5 to 12.6 ms |
| Walking among 100 people | 2.9 to 3.4 ms | 8.4 ms |

After pinning, saving, and forwarding (p95, one run with other programs running): scrolling messages 3.5 ms, tasks as a list 3.4 ms, as a board 3.3 ms, the quick switcher 9.4 ms, the search page 4.1 ms, walking 3.2 ms.

After subtasks, tags, and history (p95, one run with other programs running): scrolling messages 3.6 ms, tasks as a list 2.9 ms, as a board 3.7 ms, the quick switcher 9.7 ms, the search page 4.7 ms, walking 4.6 ms.

After editing steps and comments (p95, one run with other programs running): scrolling messages 3.7 ms, tasks as a list 3.6 ms, as a board 3.6 ms, the quick switcher 9.8 ms, the search page 4.7 ms, walking 3.6 ms.

After attaching messages and sharing tasks (p95, one run with other programs running): scrolling messages 3.5 ms, tasks as a list 3.3 ms, as a board 3.5 ms, the quick switcher 9.6 ms, the search page 4.6 ms, walking 3.3 ms.

After the task calendar, before its last scrolling fixes (p95, one run with other programs running): scrolling messages 3.4 ms, tasks as a list 3.5 ms, as a board 3.5 ms, turning the months of 5,000 tasks 4.8 ms, the quick switcher 8.8 ms, the search page 4.3 ms, walking 3.4 ms.

After the timeline, the overview, goals, and approvals: 400 frames per layout with 5,000 tasks in the test window of a release build, which paints nothing on a screen. These numbers cannot be compared with the ones above. A new row on top in every frame took (p95) 1.6 ms as a list, 2.2 ms as a board, and 1.9 ms as a timeline. A timeline at rest asks for no frames. The `perf` build has a phase for scrolling the timeline and one for leaving it alone.

Saving, in a release build with the full mock set (10,000 messages in one conversation): the main thread copies the data in 1 ms; the rest, about 10 ms for a file of 760 KB, runs beside it. Opening the first window in the test window took 13.6 ms with a saved file and 11.7 ms with the sample. The `perf` run still has to be repeated on a screen with saving on (`INUPM_DATA`).

For the sidebar, the version before the last fixes measured the same under the same load.

After the quick switcher stopped copying and sorting what it does not show (25 December 2026, median p95 of three runs, taken in turns with the version before, with other programs running): 7.2 ms instead of 11.1 ms, with the window behind another one. In front, two runs gave 7.7 and 7.9 ms. It meets the target. A reaction after every task page, the search, and the lists were visited costs 7.4 ms, because each of them follows the data. The first frame came 0.3 to 0.5 s after the start, and once 0.9 s on a very busy machine. An idle chat paints only the caret, which rests after 10 seconds; the idle phase of the `perf` build is longer than that now.

The version for the first try-out (25 December 2026, release build, 1440x900, saving on, screen locked): 68 to 70 MB after the start, with a peak of 77 MB, and 0.01 s of processor time in 40 s at rest. A session through four conversations, five task layouts, and the office, three times over, stayed at 86 to 119 MB and did not grow from one round to the next. The first frame came after 239 ms. With 5,000 more tasks, the main thread copies the data for a save in 0.9 ms, and building the file of 1.3 MB beside it takes 9 ms. Frame times on a screen follow below.

After windows, filters, and scroll positions return (25 December 2026, release build, one run on an unlocked screen, p95 of the work per frame): scrolling messages 3.9 ms, tasks as a list 3.2 ms, as a board 4.2 ms, as a timeline 3.8 ms, turning the months 5.3 ms, searching tasks and messages 6.6 ms, walking 3.5 ms, a reaction after many pages 7.3 ms. The first frame came after 218 ms, and the chat, the board, and the timeline paint nothing at rest. With saving on and an unlocked screen, the application uses 113 MB with one window and 147 to 154 MB with a second one that came back. Without any input it stops painting about 9 s after the start and uses no processor time from then on. The short bursts seen at first came from the pointer moving over the window.

After panels, the choices of every page, and exact pixels return (26 December 2026, same conditions, one run): scrolling messages 4.3 ms, tasks as a list 3.8 ms, as a board 4.5 ms, as a timeline 4.1 ms, turning the months 5.7 ms, searching tasks and messages 7.2 ms, walking 3.6 ms, a reaction after many pages 7.9 ms. The first frame came after 230 ms, and one window uses 107 MB. Windows return to their place on a second monitor, also in full screen, and to the first screen if that monitor is gone.

Pictures: 24 photos of 12 megapixels in one conversation took 258 MB in a test window. Before, 16 of them took 856 MB, and more on screen than fit in memory loaded again without an end.

With photos of people (26 December 2026, release build, three runs in turns with the version before, with other programs running, p95 of the work per frame): with a photo for everyone, scrolling messages took 4.1 to 4.3 ms, tasks as a list 3.7 to 3.8 ms, and walking 3.3 to 3.5 ms. The version before took 4.2 to 4.3 ms, 3.7 ms, and 3.5 to 3.7 ms. A decoded photo takes 36 KB for messages and lists, and 256 KB for larger places. `INUPM_PERF_PHOTO` with the path of a picture gives everyone one.

With the whole chat on the server (27 December 2026, debug builds of this version and the one before, one run each on a laptop with other programs running, a channel with 10,000 messages open): from Enter to the line in the other application 60 ms instead of 114 ms in the middle and 77 ms instead of 129 ms at most, 16 ms of processor time for each delivery instead of 22 ms, and 157 MB resident after scrolling through all 10,000 instead of 142 MB. In the domain alone, in a release build: 1.6 ms for a delivery instead of 2.7 ms, and 1.6 ms to find what changed instead of 1.2 ms.

Work excludes GPU time. At 120 Hz the time between frames cannot go below 8.3 ms, so its p95 sits just above the target even when no work is late. GPUI limits a window in the background to 30 frames per second; the `perf` build lifts that limit so that results do not depend on focus.

## 9. Accessibility

- All actions are reachable by keyboard, with visible focus.
- Status is never shown by colour alone.
- Text contrast is at least 4.5:1; meaningful shapes at least 3:1.
- Reduced motion replaces movement with an immediate change.
- VoiceOver needs a manual check before release.

## 10. Risks

| Risk | Response |
|---|---|
| Chat, tasks, and office are nearly three products | Review after M0; each milestone is usable alone |
| GPUI is still 0.x | Exact version pin, committed `Cargo.lock`, deliberate upgrades |
| Presence badges have to be learned | Text label always available; test with about 5 people |
| Mock data hides real sync problems | Views read a store and never depend on mock data directly |

## 11. Open questions

1. Final product name, with a trademark check.
2. Which backend and real-time approach follows the UI phase?
3. Which technique carries the sound and picture of calls, and does it need a server of its own?
