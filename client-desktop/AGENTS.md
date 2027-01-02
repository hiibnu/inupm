# inupm

Native desktop app for team chat and project management, with a virtual office. Rust and GPUI Kit. Without a server it runs on mock data, with a simulated sign-in. With one, people sign in to it and nothing is made up.

- Product scope: `docs/PRD.md`
- Visual rules: `docs/DESIGN.md`. Read it before changing anything visible.

## Language

- UI copy: Indonesian is the default, English is the second language. Every string lives in `locales/id.yml` and `locales/en.yml` with the same keys; a test compares them.
- Code, comments, and docs: English.

## Layout

| Crate | Holds | May depend on |
| --- | --- | --- |
| `crates/protocol` | What the app and the server say to each other: types, limits, ID layout. No I/O. Shared with the server | nothing |
| `crates/domain` | Data, rules, mock workspace. `sync/` keeps a workspace on a server and its screen the same: every field that is sent is named in `sync/diff.rs`, every field that comes back in `sync/write.rs`. The `_talk` modules beside them do so for messages, the `_projects` and `_tasks` modules (and `view_tags.rs`) for projects and tasks, `facts.rs` names every single value that can be changed and taken back, `dependents.rs` finds what falls with a refused command, `lanes.rs` says which parts of a history are held and why, and `asks.rs` what is asked for next. The `_comments` modules do the same for comments, files of tasks, and templates, `pages.rs` holds the histories and lists that only the server can put together (shown through `past.rs`), and `rebase.rs` puts the waiting commands on top of what the server says. `calls/served.rs` puts calls of a server and what the media say on the screen. The `_own` modules do the same for what a member has alone and for teams: messages that wait, the sidebar, saved views, and drafts (`shared_drafts.rs` says when words go and what was written elsewhere at the same time). The `_inbox` modules do the same for the inbox, whose items and counts only the server makes (shown through `inbox_window.rs`), and `telling.rs` says what a device tells aloud, once the disk knows that it did. `taking.rs` hands the server once what a device kept before, and `settling.rs` holds the batch in doubt, which is asked for before a snapshot. `docs.rs`, `write_docs.rs`, and `doc_queue.rs` do the same for documents, and `merge.rs` beside `sync/` puts together what two people wrote, with the same code on the server. `goals.rs` does the same for goals and check-ins, and `goal_undo.rs` beside `sync/` takes one edit of a goal back. `uploads.rs` there holds the files that a command waits for, and `finds.rs` beside it what the server found. No UI types, no I/O | protocol |
| `crates/media` | Sound and picture of a call on a server, the bell of a notice (`bell.rs`), and the entry that opens the app with the computer (`autostart.rs`). The only code that knows LiveKit, tokio, and devices, on threads of its own. Whatever links it needs `-ObjC`, see its `build.rs` | protocol |
| `crates/ui` | Theme, colour schemes, `Preferences`, tokens, type scale, shared small elements, reading and showing files (`files/`) | domain |
| `crates/chat` | Timeline, composer, thread, emoji panel with its own GIFs, reactions, find in conversation, `TaskFinder` | domain, ui |
| `crates/files` | List of files, picture viewer | domain, ui |
| `crates/docs` | List of documents, a document with its editor, comments, and history. `merging.rs` brings what others wrote into the fields while someone types | domain, ui, chat |
| `crates/channels` | Channel list, new-channel form, people picker | domain, ui |
| `crates/tasks` | List, board, calendar, timeline, project overview, filters and saved views, new-task and new-project forms, task menus, tag manager, project settings | domain, ui |
| `crates/inbox` | News on messages, tasks, approvals, goals, and documents; the saved messages, the drafts, and the scheduled messages | domain, ui |
| `crates/search` | The page that finds messages, files, documents, comments, and goals | domain, ui |
| `crates/office` | `world.rs` simulation without UI types, `view.rs`, `paint.rs`, `minimap.rs`, `list.rs` | domain, ui |
| `crates/settings` | The settings page | domain, ui |
| `crates/app` | The main window and windows for one thing, navigation, panels, shortcuts, the pages for threads, goals, approvals, calls, automation, apps, members, attendance, and sales, the sign-in screen, planned meetings, the managers for teams, rooms, and emoji. `shell/` has one module per capability. `remote/` talks to the server: `account.rs` (signing in and out), `places.rs` (opening, joining, making a workspace), `invites.rs`, `hooks.rs` (repositories at GitHub, for managers), `audit.rs` (what people did, for managers), `attendance.rs` (checking in and out), `sales.rs` (deals, for whoever sees them), `project_updates.rs` (what people said about how a project goes), `line.rs` (the order of saving, sending, and showing), `talk.rs` (parts of histories, who writes, who is there), `uploads.rs` and `cache.rs` (files up and down), `find.rs` (searching), and `keys.rs`, the only place of a session. `welcome/door.rs` is the one switch between the simulated way in and a server | all |

`Entity<Workspace>` is the only source of data. Views read from it and never keep their own copy of a task or message. All windows share it; whatever happens by the clock belongs to the main window (`Shell::keep_time`).

## Rules

- Colours come from the theme or `AppTokens`, never from literals in a view. Emoji that people type or react with are content and use the system font; the interface has drawn icons only. Only drawings (`character.rs`, `reaction.rs`, `art.rs`, the building in `paint.rs`) and the mark of Google (`google.svg`) carry their own. Presence colours only ever describe a person.
- User preferences live in the `Preferences` global and change through `Preferences::change`.
- `crates/app/src/store.rs` is the only code that reads or writes the data of the user. Tests and the `driver` and `perf` builds never touch the real folder: they stay in memory or use the folder in `INUPM_DATA`. `account.json` there says who is signed in, never the session. A workspace file that is set aside meanwhile ends in `-account`, and signing out deletes it.
- One copy of the app works in a data folder. `crates/app/src/one.rs` lets a later start bring the first one forward. `--background` opens it out of sight, which only the system uses. Tests never touch what starts with the computer: they hand over a `Starter` of their own.
- `crates/app/src/update.rs` replaces a released app with a newer one when it ends. It takes nothing that is not signed: `scripts/sign_update.py` writes what `update/release.rs` reads, so change both together, and never what released apps already read. Only `client-release.yml` sets the `INUPM_BUILD`, `INUPM_UPDATE_KEY` (the public half), and `INUPM_REPOSITORY` that make a build look for updates.
- Data in a `Workspace` is listed in the `stored!` block of its module, and a new field does not compile without it. Give a field without an obvious blank value a default there (`field = value`), so that older files still open. Never rename or reuse a stored name.
- A name on the wire in `crates/protocol` never changes its meaning. Every enum that the server can extend has an `Unknown` variant. A new record kind or field raises `RECORDS`, and only what breaks older apps raises `PROTOCOL`.
- In a workspace on a server, every entrance to something is hidden unless `Workspace::offers` its `Capability`: buttons, menus, shortcuts, slash commands, pages. Local workspaces offer everything.
- A workspace on a server holds only parts of what was said. A view never takes the length or the first of `messages` or `replies` for the whole: it asks `messages_here`, `reply_count`, `reply_window`, and `threads_here`. The same holds for tasks: `comment_count`, `comment_window`, and `is_missing_comments` for comments, `past_of` and `latest_past` for the history (`Task::history` says nothing on a server), and `talk_about` for the messages about a task. `more_button` and `rest_to_come_line` of `ui` say that more can come, or why not. It loads with `load_earlier`, `load_later`, `go_to`, or `go_to_newest`, and notifies the workspace if they say so. What is on screen in all windows goes to `look_at` in `shell/looks.rs`; the rest may be dropped at any time.
- Who is there and who writes is only true while the connection is open. It comes from `presence_of` and `typing_in`, stays in memory, and never goes into a file or a log. A person's `presence` field is only what they chose.
- Tasks in a `Workspace` stand in `held_tasks.rs`, which remembers which of them say what the server has, so that a change does not read thousands of texts. Every way to a `&mut Task` goes through it and forgets that. A new part of a task that is sent or shown belongs in `is_same_task` (`sync/write_tasks.rs`).
- Nothing is sent before `sync/` on the disk holds it, and the workspace file is written after that. Words that the server refuses are kept until the person copies them. What was refused is said in one notice with a row for each (`shell/refused/list.rs`), never in notices of their own, which would cover each other.
- A message with files waits in the queue until its files are on the server, and goes alone. The file of the person is read again part by part: if it changed, they decide. What was pasted is written to `files/` first and goes with the account.
- Pictures from the server are kept in `cache/`, one folder for each server and account, up to a limit. Nothing else puts a file of the server on the disk by itself. Signing out empties it, and losing a workspace or a message removes what belonged to it.
- A photo and an emoji are drawn anew before they leave (`Crop::cut`, `emoji_for_others`), so that no place and no time goes with them. Files in messages go as they are.
- A search on a server shows what is here at once and adds what the server finds (`with_found_messages`, `with_found_files`, `with_found_comments`). It says when only the loaded part was searched. An answer to older words is dropped.
- Shortcuts are written with `cmd!` of `ui`, never as `"cmd-…"`, also in tests: Cmd on macOS, Ctrl elsewhere. Copy that names the key takes `COMMAND_KEY`.
- A session is in the Keychain (Credential Manager on Windows, Secret Service on Linux), and in debug builds in `keys.json` (0600) in the data folder. It goes to its own server and nowhere else, and never into a log, a message, or `Debug`. No code, address, name, or text goes into a log either.
- Every request to the server is a task that the view holds: leaving drops the answer. Only what has to end anyway (`run_errand`) goes on. An unwanted session that still arrives is ended. An answer counts only in the `era` of the account that asked for it.
- Tests that need a server use `remote/tests/server.rs`, never a real one, and never the Keychain or a browser.
- Depth comes from `raised`, `sheet`, or `floating` in `crates/ui/src/elevation.rs`, never from a shadow written in a view.
- `render` stays pure: no new entities, no tasks, no I/O.
- An idle window must paint nothing. Ask for frames only while something moves.
- Ask before adding a dependency.

## Checks

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The tests of the interface are one program, `crates/app/tests/app.rs`, because linking each file by itself took CI most of an hour. Name a new file there. `cargo test -p inupm --test app news::` runs one of them. CI tests `domain` and `protocol` only on Linux. What failed there stands on the page of the run as annotations, which `.github/say_why.sh` writes. Random walks that take minutes are ignored: run them with `-- --ignored walk` after a change of `sync/`.

Start cargo in this folder: `.cargo/config.toml` is read only here, and without it nothing links on Windows. On Linux, LiveKit needs clang 21 or newer, named in `CC` and `CXX`, and `libglib2.0-dev`. Libraries that only some computers have are loaded when they are needed and never linked; `client-release.yml` checks that.

Look at a visible change in the running app:

```bash
echo 'screenshot /tmp/chat.png' | GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE=1440x900 cargo run --features driver
```

See notifications of macOS, which shows them only for an app of its own. `--env NAME=value` after `open` sets a variable:

```bash
scripts/mac_app.sh && open target/inupm.app
```

The icon on every system comes from `crates/app/icon/icon.svg`. After a change of it, draw the files beside it anew on a Mac:

```bash
scripts/icons.py
```

Work with a server from a debug build:

```bash
INUPM_DATA=/tmp/inupm-rani INUPM_SERVER=http://127.0.0.1:8787 cargo run
```

| Variable | Does |
| --- | --- |
| `INUPM_SERVER` | The server. A debug build reads it when it starts. A release build has the value it was built with and reads nothing. `http` works only for this computer |
| `INUPM_TOKEN` | Debug builds only: opens a session that `dev-seed` in `backend/` printed, without signing in. For scripts |
| `INUPM_KEYCHAIN=1` | Debug builds only: keeps the session in the Keychain, as a release build does |
| `INUPM_BROWSER=file` | Debug builds only: writes the address for signing in with Google to `browser-address` in the data folder and opens no browser. For scripts |
| `INUPM_SYSTEM=folder` | Debug builds only: a script plays the system. Choosing files takes the paths in `chosen` there, one in each line, and the clipboard is the file `clipboard` there. Copying text or a picture out of a message, and links, still use the real clipboard |
| `INUPM_MEDIA=made` | Debug builds only: calls send a tone and a moving pattern, open no device, and play nothing. What arrives of others is counted on stderr |
| `INUPM_MEDIA_PICKS=1` | Debug builds only: the app asks what to share, as it does on Windows and X11, also where the system would. Only useful with `INUPM_MEDIA=made`, which makes up a screen and a window |
| `INUPM_FRAMES=1` | With the feature `driver`: every second in which the main window painted, how many frames and what they cost, on stderr |

`backend/scripts/two_apps.py` runs two applications against one server, through lost connections, kills, refusals, and a new epoch. Run it after a change of `sync/`, `remote/`, or the server. `backend/scripts/accounts.py` does the same for signing in, invitations, several workspaces, and signing out, and leaves a picture of every step. `backend/scripts/chat.py` does it for everything in a conversation, files, and search. `backend/scripts/tasks.py` does it for projects and tasks, and `backend/scripts/inbox.py` for the inbox, planned messages, teams, and what is the same on every device of a person. `backend/scripts/calls.py` does it for calls, and `backend/scripts/github.py` for pushes at GitHub. The tests of `crates/media` that need a LiveKit run with `crates/media/scripts/livekit.py`. On Linux, CI runs those of them that a slow computer can pass.

Measure performance in a release build:

```bash
cargo run --release --features perf
```
