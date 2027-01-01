# inupm

Team chat and project management in one native desktop app, with a virtual office you can walk through. Working name.

Without a server it runs on sample data. With the address of one (`INUPM_SERVER`, see [AGENTS.md](AGENTS.md)) accounts, chat, tasks, and the inbox are real. So are calls, with sound, cameras, and a shared screen.

## Run

Needs Rust 1.100 or newer. On macOS Xcode is not required. What Windows and Linux need is in [INSTALL.md](../backend/docs/INSTALL.md#by-yourself).

```bash
cargo run --release
```

## Shortcuts

| Keys | Action |
| --- | --- |
| Cmd+K | Find a person, channel, task, message, or command |
| Cmd+Shift+F, Cmd+F | Search all messages, or the open conversation |
| Cmd+, | Settings: profile, status, colours, notifications, system |
| Cmd+Shift+O | Switch between work and office |
| Option+Up, Option+Down | Previous or next conversation |
| Cmd+[, Cmd+] | Back, forward |
| Cmd+\ | Show or hide the sidebar |
| Escape | Close the side panel |
| WASD or arrows | Walk in the office |
| Double-click | Walk to that spot |
| Cmd+=, Cmd+- | Zoom in the office |
| H | Walk to your desk |
| E, K | Wave at people near you, knock at a shut door |
| M, L | Minimap, map or list |

On Windows and Linux, Cmd is Ctrl and Option is Alt. Settings has the full list.

## Data

Workspaces, preferences, pasted pictures, and what was on screen are kept in `~/Library/Application Support/inupm`. Settings > System > Data exports, imports, and restores the sample data.

Set `INUPM_DATA` to use another folder. Builds with the `driver` or `perf` feature keep everything in memory unless it is set.

## Documents

- [Try-out guide, in Indonesian](docs/PANDUAN-UJI-COBA.md)
- [Product requirements](docs/PRD.md)
- [Design](docs/DESIGN.md)
- [Features compared with Slack and Swit](docs/FEATURES.md)
- [Working on the code](AGENTS.md)
