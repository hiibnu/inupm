# inupm backend

The server that several people share a workspace through. One Rust process with axum, sqlx, and PostgreSQL.

- How it works: `docs/ARCHITECTURE.md`. Read it before changing commands, events, delivery, or the schema, and change it together with them.
- What goes over the wire: `../client-desktop/crates/protocol`. It belongs to both sides.

## Layout

| Path | Holds |
| --- | --- |
| `src/main.rs` | Arguments and logging. Nothing else |
| `src/lib.rs` | Opening the database, the run and the end of the server |
| `src/api.rs` | The requests, who may make them, and what an error looks like |
| `src/config.rs`, `src/error.rs` | The environment, the error enum |
| `src/running.rs` | Owns every task that outlives a request |
| `src/shares.rs` | That nobody takes all connections: places for each workspace and each member |
| `src/auth/` | Sessions |
| `src/workspaces/` | `change.rs`: the one way to change a workspace. `visible.rs`: the one rule for who sees what |
| `src/chat/`, `src/tasks/` | The commands and the records of each |
| `src/sync/` | Events, what a reader must hear (`news.rs`), the sender, connections, snapshots |
| `src/dev_seed.rs` | Two companies for development. Only in debug builds |
| `migrations/` | The schema, in order. A migration that ran anywhere never changes |
| `tests/` | Tests against a real PostgreSQL, through HTTP and WebSocket. `common/` holds a small application that follows deliveries |
| `scripts/two_apps.py` | Two real applications and one real server, end to end. What it needs stands at its top |
| `compose.yml` | PostgreSQL and a mailbox for development |

May depend by path on `inupm-protocol`, and on `inupm-domain` for pure rules such as `Access::may`. On nothing else in `client-desktop/`.

## Rules

- Every change of a workspace locks its row in `workspace_counters` first, and ends with events and one new `seq`. `workspaces::accept` does this. Nothing writes around it.
- Every command checks the rights itself, on the server. Missing, deleted, taken, and forbidden get the same answer.
- Every query names the `workspace_id`.
- An event never holds content.
- SQL goes through `sqlx::query` and `query_as` with bound parameters, not through the checked macros. Every query is reached by a test.
- Use nothing that only PostgreSQL 18 has.
- Logs hold IDs, kinds, counts, and durations. Never a text, a name, a token, or an address.
- Nothing records when someone was last active.
- Channels are bounded, network calls have a timeout, and every task has an owner that holds its `JoinHandle`.
- Ask before adding a dependency. Approved, and added when first used: `tower-http`, `serde`, `hmac`, `sha2`, `getrandom`, `reqwest`, `lettre`, `object_store`.

## Run

| Variable | Meaning |
| --- | --- |
| `DATABASE_URL` | PostgreSQL. Needed |
| `INUPM_LISTEN` | Address and port. `127.0.0.1:8787` without it |
| `INUPM_DB_CONNECTIONS` | To the database, at most. 10 without it |
| `RUST_LOG` | `info` without it |

```bash
docker compose up -d
export DATABASE_URL=postgres://inupm:inupm@127.0.0.1:5432/inupm
cargo run -- dev-seed
cargo run
```

Migrations run at the start. `dev-seed` prints one line per person: name, workspace, member, token.

## Checks

`#[sqlx::test]` makes a database for each test on the server in `DATABASE_URL`, whose user must be allowed to create databases.

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

After a change of what goes over the wire, also both applications against the server:

```bash
cargo build && (cd ../client-desktop && cargo build --features inupm/driver)
scripts/two_apps.py /tmp/two-apps
```
