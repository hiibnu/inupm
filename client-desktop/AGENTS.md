# inupm

Native desktop app for team chat and project management, with a virtual office. Rust and GPUI Kit. The current phase is UI only, on mock data.

- Product scope: `docs/PRD.md`
- Visual rules: `docs/DESIGN.md`. Read it before changing anything visible.

## Language

- UI copy: Indonesian is the default, English is the second language. Every string lives in `locales/id.yml` and `locales/en.yml` with the same keys; a test compares them.
- Code, comments, and docs: English.

## Layout

| Crate | Holds | May depend on |
| --- | --- | --- |
| `crates/domain` | Data, rules, mock workspace. No UI types | nothing |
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
| `crates/app` | The main window and windows for one thing, navigation, panels, shortcuts, the pages for threads, goals, approvals, calls, automation, apps, and members, the sign-in screen, planned meetings, the managers for teams and emoji. `shell/` has one module per capability | all |

`Entity<Workspace>` is the only source of data. Views read from it and never keep their own copy of a task or message. All windows share it; whatever happens by the clock belongs to the main window (`Shell::keep_time`).

## Rules

- Colours come from the theme or `AppTokens`, never from literals in a view. Emoji that people type or react with are content and use the system font; the interface has drawn icons only. Only drawings (`character.rs`, `reaction.rs`, `art.rs`, the building in `paint.rs`) and the mark of Google (`google.svg`) carry their own. Presence colours only ever describe a person.
- User preferences live in the `Preferences` global and change through `Preferences::change`.
- `crates/app/src/store.rs` is the only code that reads or writes the data of the user. Tests and the `driver` and `perf` builds never touch the real folder: they stay in memory or use the folder in `INUPM_DATA`.
- Data in a `Workspace` is listed in the `stored!` block of its module, and a new field does not compile without it. Give a field without an obvious blank value a default there (`field = value`), so that older files still open. Never rename or reuse a stored name.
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

Measure performance in a release build:

```bash
cargo run --release --features perf
```
