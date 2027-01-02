# Features compared with Slack and Swit

Researched on 24 December 2026 from the public help pages of both products. "No" means that those pages do not mention the feature, which is not proof that it does not exist. Plans and regions can differ.

Of 80 features, inupm has 70 and has 10 in part. What is wanted but not started is under "Wanted next" and not counted. Everything starts from mock data in this phase and is kept on this computer only, with export and import as one file.

"Backend" marks features that need a server before they can really work. The rest can be built in the UI phase.

## Messaging

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Write and read messages in channels and direct messages | Yes | Yes | Done |  | Grouping, day dividers, Enter to send. Mock only: messages stay on this computer, and sample colleagues answer now and then. |
| Edit and delete your own messages | Yes | Yes | Done |  | In place, in the timeline and in threads. Deleting offers undo; a message with replies leaves its place. |
| Emoji reactions | Yes | Yes | Done |  | Six drawn reactions first, then any emoji. Names under the pointer and with the keyboard. Reactions to your messages are one inbox item. Mock only: simulated colleagues now and then react to a new message. |
| Emoji picker, including your own custom emoji | Yes | Yes | Done |  | About 400 emoji with Indonesian and English names, recent ones, and `:name` while typing. Your own images up to 512 KB, shown still. They cannot be renamed. |
| GIF picker | Yes | No | Done |  | Ten GIFs drawn for this project, found by name or occasion and sent at once. An outside GIF service is left out on purpose, so nobody outside learns what is searched. |
| Text formatting: bold, italic, lists, code | Yes | Yes | Done |  | Typed marks, four shortcuts and a menu, in messages, threads and comments. The field shows the marks, not the result. |
| Mention a person with @ | Yes | Yes | Done |  | Suggestions while typing, by keyboard or pointer, with full name and role. Two people with the same first name are written in full. Mock only: no real person is told. |
| Mention a whole group or team | Yes | Yes | Done |  | @kanal, @sini, and teams made in the settings. Asks before calling more than five people. Not offered in comments on tasks. |
| Drafts kept per conversation | Yes | No | Done |  | For conversations, thread replies and task comments, with a page that lists them all. |
| Send a message later | Yes | No | Partial | Needed | Messages and thread replies, listed with the drafts, with edit, move, send now, and undo. Missing: sending while the app is closed, which needs a server. Swit: not found on the pages read. |
| Pin messages to a conversation | Yes | Yes | Done |  | Also replies in threads. Listed in the details, with who pinned them. |
| Save messages for later | Yes | Yes | Done |  | A page of its own, with undo. Reminders are not possible yet. |
| Forward a message to another conversation | Yes | Yes | Done |  | To one conversation or person at a time, with a note and undo. |
| Unread markers and counts | Yes | Yes | Done |  | 'Baru' divider, sidebar dot and mention count, jump to latest. Mock only: no new unread messages arrive. |
| Mark a conversation as unread again | Yes | No | Done |  | From the last message on, or from any earlier one. Swit lists it for notifications only. |
| Failed message with a resend button | No | No | Partial | Needed | Sending, sent and failed, with retry and delete, and a queue while offline. Missing: a real connection; a switch in the settings simulates it. |

## Channels

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Create channels, public or private | Yes | Yes | Done |  | Name, purpose, people and privacy. Managers can change them later, and each change leaves a line in the channel. |
| Browse, join and archive channels | Yes | Yes | Done |  | A page with a search field and three filters. Channels can be read before joining, left, archived and reopened. |
| Start a new direct or group chat | Yes | Yes | Done |  | The same people always lead to the same chat. People can be added to a group and removed. Adding someone to a chat of two starts a new group. |
| Star and mute conversations | Yes | Yes | Done |  | Both from the menu of a sidebar row. Muting is also in the settings and in the details. |
| Group channels into your own sidebar sections | Yes | Yes | Done |  | Also for chats. Sections can be renamed, moved, folded, sorted and deleted. Rows and sections move by dragging or keyboard, and a filter shows only what is unread. In Swit, folders are for starred channels. |
| Limit who may post, and name channel managers | Yes | No | Done |  | Everyone or managers only. Managers edit the channel, remove people and name others. Mock only: nothing enforces it outside the app. |
| Extra spaces in a channel for lasting content | Yes | Yes | Done |  | Messages, files, documents, and tasks as fixed sides, remembered per channel. No own tabs or folders. Slack: tabs and folders. Swit: Ideas tab. |
| Two conversations side by side | Yes | Yes | Done |  | Two sides with their own composer, next to the right panel. Conversations, tasks and documents also open in windows of their own, which return after a restart. |
| Channel linked to its project | No | Yes | Done |  | Chosen in the details of the channel. New tasks start there, and tasks, files, and documents of the project show in the channel. The overview of the project lists its channels. One project per channel. |

## Threads

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Reply in a thread | Yes | Yes | Done |  | Right-panel thread with reply count and faces on the message. Replies can become tasks or join one. |
| Also send a thread reply to the channel | Yes | No | Done |  | A choice below the reply. Both stay the same message, also after editing or deleting. Not offered when answering on the page of threads. |
| One view of all threads you follow | Yes | No | Done |  | A page with those that have something new first, and replies in place. Follow and unfollow, with undo. |

## Inbox

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| One inbox for mentions, replies and assigned tasks | Yes | Yes | Done |  | Also comments, reactions, dates, approvals, goals, documents, and missed calls, one row per object. Filters, read/unread, clear, remind later, undo, and full keyboard use. Items arise from what happens in the workspace. Slack's Activity view does not list assigned tasks. |

## Search

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Jump anywhere with Cmd+K | Yes | No | Done |  | Finds channels, people, projects, tasks, files, documents, messages and commands. Swit's help pages do not mention an equivalent. |
| Recently visited places | No | Yes | Done |  | Cmd+K lists the last five places first, and Cmd+[ / Cmd+] go back and forward. Starts over on quit. Swit lists up to 10. |
| Search message text | Yes | Yes | Done |  | Messages and thread replies, on a page of its own and in Cmd+K, next to files, documents, comments on tasks, and goals, with counts. The last searches are offered again. |
| Narrow search results by person, place or date | Yes | Yes | Done |  | By author, conversation, days, and whether there is a file or a link. Swit lists workspace, member and location, not date. |
| Find within the open conversation | Yes | No | Done |  | Cmd+F marks the words and steps through them. Threads are searched from the search page. |

## People

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Show who is available | Yes | Yes | Partial |  | Set your own availability and a status message with an end time. Missing: automatic away, which the product leaves out on purpose. |
| Open a colleague's profile | Yes | Yes | Done |  | From a face or name in chat, tasks, comments, and the office. Name, role, team, phone, email, local time, status, and tasks, with ways to write and to visit. Your own details are edited in the settings. |

## Preferences

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Indonesian and English interface | Yes | Yes | Done |  | Switches at once and is remembered. |
| Editable name, role, and avatar | Yes | Yes | Done |  | The avatar is a photo, placed in a dialog, or a character the user draws from parts. Swit does not let people change their name. |
| Status message with an end time | Yes | Yes | Done |  | Four suggestions or your own words. The end time is documented for Slack only. |
| Light, dark, or system | Yes | Yes | Done |  | Remembered. |
| Colour schemes, and one of your own | Yes | No | Done |  | Eight schemes, or two colours of your own with contrast kept. |
| Text size and reduced motion | Yes | No | Done |  | Four sizes. Motion follows the system or your choice. |
| Open with the computer | Yes | Not found | Done |  | A switch in the settings, on macOS, Windows, and Linux. The app opens out of sight, and starting it again brings it forward. |
| Update itself | Yes | Not found | Done |  | From the releases at GitHub, signed, when the app closes. Only where the app may write in its own folder. |

## Notifications

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Choose what may ask for attention, and mute conversations | Yes | Yes | Done |  | All, mentions, or nothing per conversation, muting for an hour or until tomorrow, and keywords that count as a mention. |
| System notifications, sounds, and app badge | Yes | Yes | Partial |  | Notices inside the window with open and reply, notifications of the system while nobody works in it, a sound of its own, a count in the window title, and a badge in the Dock. They go on while the window is closed or minimized, and from sign-in on if the app opens with the computer. Missing: anything after quitting, and a badge on the icon on Windows and Linux. |
| Do not disturb, by timer or schedule | Yes | Yes | Done |  | For 30 minutes, an hour, until tomorrow, or on chosen days of the week. Colleagues see it, and what came in is told at the end. The hours are the same on every chosen day. |

## Tasks

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Turn a message into a task | Yes | Yes | Done |  | Prefilled form, live task card under the message, the message in the task details, and undo. One task per message. Slack's version is a personal to-do. |
| Attach a message to an existing task | No | Yes | Done |  | From the message menu or A, with a search by title or key, detaching and undo. Also for replies in threads. |
| Share a task into a chat | No | Yes | Done |  | To one conversation or person, with an optional note, a live card and undo. Dragging a task into a chat does not work. |
| Task list with grouping, sorting and filters | Yes | Yes | Done |  | Groups by status, owner, priority or tag, three sort orders, title search, and combined filters by owner, tag, status, priority, due date and the project's own fields. Projects can be created, renamed, archived and reopened, but not by guests. |
| Task board with drag and drop | Yes | Yes | Done |  | Columns by status, owner, priority or tag. Dragging or moving a card by keyboard changes that property. |
| Save a set of filters as a named view | Yes | Yes | Done |  | Layout, filters, sort order and grouping, for a project or My tasks. Update, rename and delete, with undo. Views are personal and cannot be shared. |
| My tasks across all projects | Yes | Yes | Done |  | As a list by due date, a board, or a calendar, with sorting. Includes a private project that only you see. Slack's nearest match is its personal To-dos. |
| Create a task with owner, status, due date and priority | Yes | Yes | Done |  | The form and panel edit these fields, with a start date and an optional time of day. Slack documents assignee and due date, not priority. |
| Task description and editable title | No | Yes | Done |  | Both change in the panel. The description takes the same formats and names as a message. Swit mentions descriptions only through its AI drafting tool. |
| Tags, colour labels and several owners per task | No | Yes | Done |  | Tags with colours, made while typing, and a tag filter on project pages. They can be renamed, recoloured, merged and deleted, with undo. One owner stays accountable and any number of people can help. |
| Checklist inside a task | No | Yes | Done |  | Add, tick, edit, move and delete steps, give them an owner and a due date, and turn them into tasks or subtasks, with undo. |
| Subtasks | Yes | Yes | Done |  | One level deep, made in the panel of the task. Existing tasks of the same project can be attached and detached, with undo. |
| Link related tasks | No | Yes | Done |  | Related, blocked by, or blocks, with undo and a mark on tasks that wait. Circles are refused. Swit documents a link, not a blocking dependency. |
| Comments on a task | Yes | Yes | Done |  | Add, edit and delete your own, with undo, react with any emoji, and reply with a quote that leads to the original. Comments of others on your tasks reach the inbox. |
| History of changes on a task | No | Yes | Done |  | Who changed what and when, folded in the panel. The latest handoff stays in view above it, which is not listed for Slack or Swit. |
| Move, duplicate or delete a task | No | Yes | Done |  | From the panel, the menu and the keyboard, with undo. An old key still finds a moved task. One task at a time. Swit documents move, convert and duplicate, not delete. |
| Custom fields and custom statuses | Yes | Yes | Done |  | Set up per project: statuses with a name, colour and order, and six kinds of fields that can be shown in the list and used as filters. No formulas or fields shared between projects. Slack lists fields only. |
| Templates and repeating tasks | No | Yes | Done |  | A task or the open tasks of a project as a template. A repeating task makes the next one when it is finished; making one on a fixed date without that would need a server. |
| Calendar view of tasks | No | Yes | Done |  | By month or week, for a project and for My tasks. Drag or use the keyboard to change dates. A start date makes a task a bar across its days. |
| Timeline (Gantt) and project dashboards | No | Yes | Done |  | Bars, zoom, and lines between blocking tasks, for a project and for My tasks. Each project has an overview whose numbers open the matching list. It cannot be arranged. |
| All projects on one page, with client, category, deadline and health | No | No | Done |  | Each row also counts finished and late tasks. Search by name, client, category or prefix, with choices for one category and for projects at risk, overdue or archived. A project has one category, typed freely, with those in use to choose from. People set the health themselves. Guests see none of it. On a server, a project also has a log of status updates with notes, and each one sets its health. A report of one project can be copied from its overview. Missing: renaming a category in all projects at once. |
| Members of a project, and projects for them only | No | No | Done |  | Everybody but guests can say who works on a project, and whether only they see it. Owners and admins always do. Guests read and comment in projects, and change nothing. Also in a workspace on a server. A goal counts only the tasks that the reader sees, so it can show a lower number to whoever does not see a restricted project. |
| Goals (OKR) and approval requests | No | Yes | Done |  | Goals per quarter with results, check-ins, and links to work. Requests with one or several approvers and files, in chat, tasks, and the inbox. Both also work in a workspace on a server: everybody but guests shares the goals, and only whoever asked and the approvers read a request. Mock only: the sample colleagues who answer in a local workspace. Both are plug-ins in Swit. |
| Leave | No | No | Done |  | Annual, sick, permit, and unpaid, as approval requests. 12 days of annual leave a year, only work days count, managers of a company on a server enter its holidays and can give someone another number of days, and two leaves of one person cannot meet. Approvers see what is due meanwhile, and everybody but guests sees who is away in the next 30 days, without the type or the reason. Also in a workspace on a server. |
| Attendance | No | No | Done | Needed | People check in and out themselves, with breaks and work outside the office, by the clock of the server. Everyone sees their own days month by month, a year back, with a sum that can be copied into a spreadsheet; owners and admins see everybody for today only. Only in a workspace on a server. A shift over midnight counts as two days. |
| Sales pipeline | No | No | Done | Needed | Deals with a client, a value in rupiah, and someone in charge, in five stages. Shows the value per stage, the open pipeline, and the win rate. A deal can have a target date, a contact, and a project, and a search finds all of it. Contacts are a list of their own, with a client, a job, a phone number, and an email address. Owners and admins see it, and members whom they choose. Only in a workspace on a server, and only with a connection. Missing: reminders of target dates, and a forecast per month. |

## Files

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Send files and images with a preview | Yes | Yes | Partial | Needed | Chosen, dropped or pasted, in messages, replies, comments and tasks, with a viewer and lists per channel and project. Missing: files reach nobody else, which needs storage. |
| Shared documents with comments and versions | Yes | No | Partial | Needed | Pages of a channel or project with autosave, versions, comments and tasks from a line. In a workspace on a server two people can write at once: their changes are put together every few seconds. Missing: seeing each other write letter by letter, tables, and pictures. Slack calls this Canvas. |

## Calls

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Voice and video calls with screen sharing | Yes | No | Partial | Needed | The whole interface: ringing, tiles, mute, reactions, chat, notes, tasks, and planned meetings with reminders. On a server a company sets up its own meeting rooms. Sound, picture, and screen are real in a workspace on a server. Built for macOS, Windows, and Linux, and proven with real devices only on macOS. Office rooms are the same calls. Swit relies on Google Meet and Microsoft Teams; its 2023 blog said it had no built-in calls. |

## Office

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Virtual office map with walking, minimap and list view | No | No | Done |  | Desks, rooms, pan, zoom and a keyboard list. Mock only: colleagues do not walk and no other real user is connected. Not listed for Slack or Swit. |
| Knock on rooms, wave, visit and see who can hear you | No | No | Partial | Needed | The interface works. Missing: real people and sound; answers to a knock or wave are automatic. |

## Automation and apps

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| No-code automation, slash commands and connected apps | Yes | Yes | Partial | Needed | Rules in one sentence per channel or project, with a test run, a history, and a stop against loops, and nine slash commands. In a workspace on a server the server runs the rules, also while the app is closed, with the access of whoever saved them last. On a server, pushes to a GitHub repository show in a channel. Missing: other services, and pull requests and issues of GitHub; in a local workspace four example apps post samples only. In a local workspace rules rest while the app is closed. Slash commands are listed for Slack only; Swit lists Google, Microsoft, store apps and webhooks. |

## Admin

| Feature | Slack | Swit | inupm | Backend | Notes |
|---|---|---|---|---|---|
| Accounts, roles, guests and several workspaces | Yes | Yes | Partial | Needed | Four roles that the interface follows, invitations, member management with undo, two sample workspaces, making a new one, and one way to sign up and sign in with a code or with Google, for several accounts on one computer. On a server also a list of devices with a way to sign them out, and a server can let only owners make workspaces. Missing: real accounts, email, and connection to Google, and sync. |

## Wanted next

Nothing at the moment.

## Suggested order

Work that needs no backend, most useful first.

1. Starting with the computer, so that news arrives without opening the app first.
