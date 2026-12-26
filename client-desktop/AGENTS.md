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
| `crates/domain` | Data, rules, mock workspace. `sync/` keeps a workspace on a server and its screen the same: every field that is sent is named in `sync/diff.rs`, every field that comes back in `sync/write.rs`. No UI types, no I/O | protocol |
| `crates/ui` | Theme, colour schemes, `Preferences`, tokens, type scale, shared small elements, reading and showing files (`files/`) | domain |
| `crates/chat` | Timeline, composer, thread, emoji panel with its own GIFs, reactions, find in conversation, `TaskFinder` | domain, ui |
| `crates/files` | List of files, picture viewer | domain, ui |
| `crates/docs` | List of documents, a document with its editor, comments, and history | domain, ui, chat |
| `crates/channels` | Channel list, new-channel form, people picker | domain, ui |
| `crates/tasks` | List, board, calendar, timeline, project overview, filters and saved views, new-task and new-project forms, task menus, tag manager, project settings | domain, ui |
| `crates/inbox` | News on messages, tasks, approvals, goals, and documents; the saved messages, the drafts, and the scheduled messages | domain, ui |
| `crates/search` | The page that finds messages, files, documents, comments, and goals | domain, ui |
| `crates/office` | `world.rs` simulation without UI types, `view.rs`, `paint.rs`, `minimap.rs`, `list.rs` | domain, ui |
| `crates/settings` | The settings page | domain, ui |
| `crates/app` | The main window and windows for one thing, navigation, panels, shortcuts, the pages for threads, goals, approvals, calls, automation, apps, and members, the sign-in screen, planned meetings, the managers for teams and emoji. `shell/` has one module per capability. `remote/` talks to the server: `account.rs` (signing in and out), `places.rs` (opening, joining, making a workspace), `invites.rs`, `line.rs` (the order of saving, sending, and showing), and `keys.rs`, the only place of a session. `welcome/door.rs` is the one switch between the simulated way in and a server | all |

`Entity<Workspace>` is the only source of data. Views read from it and never keep their own copy of a task or message. All windows share it; whatever happens by the clock belongs to the main window (`Shell::keep_time`).

## Rules

- Colours come from the theme or `AppTokens`, never from literals in a view. Emoji that people type or react with are content and use the system font; the interface has drawn icons only. Only drawings (`character.rs`, `reaction.rs`, `art.rs`, the building in `paint.rs`) and the mark of Google (`google.svg`) carry their own. Presence colours only ever describe a person.
- User preferences live in the `Preferences` global and change through `Preferences::change`.
- `crates/app/src/store.rs` is the only code that reads or writes the data of the user. Tests and the `driver` and `perf` builds never touch the real folder: they stay in memory or use the folder in `INUPM_DATA`. `account.json` there says who is signed in, never the session. A workspace file that is set aside meanwhile ends in `-account`, and signing out deletes it.
- Data in a `Workspace` is listed in the `stored!` block of its module, and a new field does not compile without it. Give a field without an obvious blank value a default there (`field = value`), so that older files still open. Never rename or reuse a stored name.
- A name on the wire in `crates/protocol` never changes its meaning. Every enum that the server can extend has an `Unknown` variant. A new record kind or field raises `RECORDS`, and only what breaks older apps raises `PROTOCOL`.
- In a workspace on a server, every entrance to something is hidden unless `Workspace::offers` its `Capability`: buttons, menus, shortcuts, slash commands, pages. Local workspaces offer everything.
- Nothing is sent before `sync/` on the disk holds it, and the workspace file is written after that. Words that the server refuses are kept until the person copies them.
- A session is in the Keychain, and in debug builds in `keys.json` (0600) in the data folder. It goes to its own server and nowhere else, and never into a log, a message, or `Debug`. No code, address, name, or text goes into a log either.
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

Look at a visible change in the running app:

```bash
echo 'screenshot /tmp/chat.png' | GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE=1440x900 cargo run --features driver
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

`backend/scripts/two_apps.py` runs two applications against one server, through lost connections, kills, refusals, and a new epoch. Run it after a change of `sync/`, `remote/`, or the server. `backend/scripts/accounts.py` does the same for signing in, invitations, several workspaces, and signing out, and leaves a picture of every step.

Measure performance in a release build:

```bash
cargo run --release --features perf
```
