# inupm

Native desktop app for team chat and project management, with a virtual office. Rust and GPUI Kit. Local workspaces run on mock data; shared ones talk to the server in `backend/`, which is being built.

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
| `crates/app` | The main window and windows for one thing, navigation, panels, shortcuts, the pages for threads, goals, approvals, calls, automation, apps, and members, the sign-in screen, planned meetings, the managers for teams and emoji. `shell/` has one module per capability. `remote/` talks to the server: two threads that wait for it, and the order of saving, sending, and showing | all |

`Entity<Workspace>` is the only source of data. Views read from it and never keep their own copy of a task or message. All windows share it; whatever happens by the clock belongs to the main window (`Shell::keep_time`).

## Rules

- Colours come from the theme or `AppTokens`, never from literals in a view. Emoji that people type or react with are content and use the system font; the interface has drawn icons only. Only drawings (`character.rs`, `reaction.rs`, `art.rs`, the building in `paint.rs`) and the mark of Google (`google.svg`) carry their own. Presence colours only ever describe a person.
- User preferences live in the `Preferences` global and change through `Preferences::change`.
- `crates/app/src/store.rs` is the only code that reads or writes the data of the user. Tests and the `driver` and `perf` builds never touch the real folder: they stay in memory or use the folder in `INUPM_DATA`.
- Data in a `Workspace` is listed in the `stored!` block of its module, and a new field does not compile without it. Give a field without an obvious blank value a default there (`field = value`), so that older files still open. Never rename or reuse a stored name.
- A name on the wire in `crates/protocol` never changes its meaning. Every enum that the server can extend has an `Unknown` variant. A new record kind or field raises `RECORDS`, and only what breaks older apps raises `PROTOCOL`.
- In a workspace on a server, every entrance to something is hidden unless `Workspace::offers` its `Capability`: buttons, menus, shortcuts, slash commands, pages. Local workspaces offer everything.
- Nothing is sent before `sync/` on the disk holds it, and the workspace file is written after that. Words that the server refuses are kept until the person copies them.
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

Work with a server from a debug build, with what `dev-seed` in `backend/` prints:

```bash
INUPM_DATA=/tmp/inupm-rani INUPM_SERVER=http://127.0.0.1:8787 INUPM_TOKEN=... cargo run
```

`backend/scripts/two_apps.py` runs two applications against one server, through lost connections, kills, refusals, and a new epoch. Run it after a change of `sync/`, `remote/`, or the server.

Measure performance in a release build:

```bash
cargo run --release --features perf
```
