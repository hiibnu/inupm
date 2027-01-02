# inupm

One repository, one folder per part. Each part has its own `AGENTS.md` with its layout, rules, and checks. Read that one before changing anything in it, and run its commands from its folder.

| Folder | Holds |
| --- | --- |
| `client-desktop/` | The desktop app: Rust and GPUI Kit. Rules: `client-desktop/AGENTS.md` |
| `backend/` | The server for shared workspaces: Rust and PostgreSQL. Rules: `backend/AGENTS.md` |

- Product scope: `client-desktop/docs/PRD.md`
- Code, comments, and docs are in English. UI copy is in Indonesian first, then English.
- Nothing in `client-desktop/` may depend on a file outside that folder. `backend/` may depend on `client-desktop/crates/protocol` and `client-desktop/crates/domain`.
- `.github/workflows/client-desktop.yml` runs the checks of the desktop app on macOS, Windows, and Linux.
- `.github/workflows/backend.yml` runs the checks of the server on Linux, with the services of `backend/compose.yml`.
- `.github/workflows/client-release.yml` builds the app for people to use, for the server that is entered when it is started by hand, and publishes it as a signed release.
- How both sides stay the same: `backend/docs/ARCHITECTURE.md`. A change to it or to `protocol` concerns both folders.
