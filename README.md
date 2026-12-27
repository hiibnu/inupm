# inupm

Team chat and project management in one native desktop app, with a virtual office you can walk through. Working name.

| Folder | Holds |
| --- | --- |
| [`client-desktop/`](client-desktop/README.md) | The desktop app in Rust and GPUI Kit, with its product and design documents |
| [`backend/`](backend/AGENTS.md) | The server for shared workspaces in Rust and PostgreSQL, with its [architecture](backend/docs/ARCHITECTURE.md) |

The backend is being built. Accounts, invitations, chat, tasks, the inbox, scheduled messages, and teams work, and drafts, stars, and saved views are the same on every device of a person. Without a server the app runs on sample data on one computer.

To run it for your companies, follow the [guide for a VPS](backend/docs/INSTALL.md).

## Run the app

```bash
cd client-desktop
cargo run --release
```

New here? Start with the [try-out guide, in Indonesian](client-desktop/docs/PANDUAN-UJI-COBA.md).
