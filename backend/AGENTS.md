# inupm backend

The server that several people share a workspace through. One Rust process with axum, sqlx, and PostgreSQL.

- How it works: `docs/ARCHITECTURE.md`. Read it before changing commands, events, delivery, or the schema, and change it together with them.
- What goes over the wire: `../client-desktop/crates/protocol`. It belongs to both sides.

## Layout

| Path | Holds |
| --- | --- |
| `src/main.rs` | Arguments and logging. Nothing else |
| `src/lib.rs` | Opening the database, the run and the end of the server |
| `src/api.rs`, `src/api/` | The requests, who may make them, and what an error looks like |
| `src/config.rs`, `src/error.rs` | The environment, the error enum |
| `src/operating.rs` | What the program does for whoever runs the server: `healthy`, `schema`, `notify`. `main.rs` adds `settings`, which only reads the environment |
| `src/running.rs` | Owns every task that outlives a request |
| `src/patience.rs` | That a connection which leads nowhere is ended |
| `src/shares.rs` | That nobody takes all connections: places for each workspace and each member |
| `src/door.rs` | How many requests, and how many snapshots, run at once for one address and for all |
| `src/limits.rs` | How much one person may do in a while |
| `src/cleaning.rs`, `src/files/cleaning.rs` | Remove for good what was deleted long ago, and files that nothing uses |
| `src/jobs.rs` | What the server does by itself at a time, once each. Nothing but the triggers in the database makes a job |
| `src/auth/` | Sessions, signing in with a code and with Google, the limits |
| `src/mail/` | The mails, what they say in each language, and sending them |
| `src/workspaces/` | `change.rs`: the one way to change a workspace. `by_itself.rs`: the same without a request, for a job. `visible.rs`: the one rule for who sees what. `held.rs`: the ceilings of what a snapshot carries. Making a workspace, people, invitations |
| `src/chat/` | The commands and the records of conversations, and which task a message is about (`links.rs`, `about.rs`). `later.rs`: messages that wait for their time |
| `src/own/` | What a member sets up for themselves, which nobody else ever hears of: `sidebar.rs`, `views.rs`, `drafts.rs`, `settings.rs`. `taking.rs` takes over what a device kept before, `cleaning.rs` removes what is about places out of sight |
| `src/inbox/` | What waits for a member: `making.rs` which event makes which item for whom, `dates.rs` what the morning says about tasks, `reading.rs` what a member does with items, `records.rs` pages and deliveries, `counts.rs`. Whether an item is there at all is only in the view `known_items` |
| `src/calls/` | Who is in a call, and LiveKit: tokens, requests, what it tells |
| `src/meetings/` | Meetings that people plan in a conversation: who may change one, and when one can go there. `records.rs` which of them anyone hears of, `rooms.rs` the rooms that they take |
| `src/approvals/` | Requests for approval: who may ask, answer, and take back, and the only place that writes where one stands. `records.rs` who gets which, `forget.rs` what happens to one when its task or its card goes for good |
| `src/docs/` | Documents of channels and projects, and the only place that writes them. `writing.rs` puts together what two people wrote and keeps versions, `places.rs` which line a comment is about, `comments.rs`, `records.rs`, `versions.rs` a page of older ones, `forget.rs` what goes for good |
| `src/goals/` | Goals of a quarter with their results, links, and check-ins, and the only place that writes them. `mod.rs` keeps guests out before anything else, `writing.rs` the goals, `check_ins.rs`, `records.rs`, `forget.rs` what happens to one when a task that it counts goes for good |
| `src/rules/` | Rules that people make without code. `mod.rs` finds one and says who may save it, `writing.rs` the commands, `plans.rs` what a plan may say, `hearing.rs` which rules have something to answer, `clock.rs` times and late tasks, `running.rs` and `deeds.rs` how one answers, `words.rs` what it is about, `records.rs` |
| `src/github/` | Repositories at GitHub that write into a channel. `hooks.rs` who connects one, `receiving.rs` the one request that comes without a session, `push.rs` what of it counts |
| `src/attendance.rs` | Checking in and out: a history for whom it is about, and today for managers |
| `src/sales.rs` | Deals, and who sees them: managers, and members whom they chose |
| `src/audit.rs` | What people did to run the workspace: writing an entry, and a page for managers |
| `src/teams.rs` | Teams, and who is called in a text |
| `src/projects/` | Projects, and what belongs to one: statuses (`stages.rs`), fields and options, templates, and the log of how it goes (`updates.rs`). Tags, which belong to the workspace (`tags.rs`) |
| `src/tasks/` | Tasks and all that hangs on them. `mod.rs` finds a task and the project it is in, and who may work there. `stage.rs` is the only place that changes a status, `history.rs` the only one that writes a history. `lists.rs`: the order of steps, fields, and tags. `repeating.rs` makes the next task of a series, `changes.rs` reads a history for one reader, `forget.rs` removes tasks and comments for good |
| `src/files/` | The bytes: `uploads.rs` part by part, `downloads.rs` and who may read, `attach.rs` what a message brings, `picture.rs` what is shown as a picture, `depot.rs` the only place that touches the folder |
| `src/search/` | Looking for messages, comments, and their files |
| `src/sync/` | Events, what a reader must hear (`news.rs`), the sender and its connections (`hub.rs`, `live.rs`), parts of histories (`loads.rs`), who writes and who is there (`ephemeral.rs`), snapshots, and what the server announces (`mod.rs`) |
| `src/dev_seed.rs` | Two companies for development. Only in debug builds |
| `migrations/` | The schema, in order. A migration that ran anywhere never changes |
| `tests/` | Tests against a real PostgreSQL, through HTTP and WebSocket. `common/` holds a small application that follows deliveries and holds parts of histories (`copy.rs`), what people do with tasks (`work.rs`) and set up for themselves (`own.rs`), what an inbox shows and what is due (`inbox.rs`), the way to the mailbox, a Google that runs in the test, and what was logged |
| `scripts/two_apps.py` | Two real applications and one real server, end to end. What it needs stands at its top |
| `scripts/accounts.py` | Real people from the first screen to the last: codes out of the mailbox, a Google and a browser that the script plays, invitations, several workspaces, signing out. A picture of every step |
| `scripts/chat.py` | The whole chat in three stages side by side: `talk`, `files`, and `past`, each with a server, a database, and applications of its own. A picture of every step. What the stages share is in `scripts/chat_stage.py` |
| `scripts/tasks.py` | Projects and tasks in three stages side by side: `project`, `panel`, and `links`, with the classes of `chat.py`. What the stages share is in `scripts/tasks_stage.py` |
| `scripts/inbox.py` | What is for one person, with three applications, two of them of one member, in three stages side by side: `news` (inbox, notices, muting, teams), `later` (planned messages, reminders, dates), and `own` (drafts, stars, sections, views, refusals). What the stages share is in `scripts/inbox_stage.py` |
| `scripts/github.py` | Connecting a repository in the application, and signed pushes as GitHub sends them, which two people see. A picture of every step |
| `scripts/calls.py` | Calls with made sound and pictures, on macOS and with Docker, in three stages side by side, each with a LiveKit of its own: `direct` (ringing, two devices, everything inside of a call, what it costs), `channel` (three people, losing access, the line afterwards), and `breaks` (the server, LiveKit, and an application killed). What the stages share is in `scripts/calls_stage.py` |
| `scripts/load.py` | A thousand open connections of several hundred people, how long a message takes to all of them, and all of them coming back at once. Only against a database to throw away |
| `scripts/deploy.py` | The server as on a VPS, with nothing but the commands of `docs/INSTALL.md`, in six stages side by side: `life` (two applications, an update, the way back, a lost VPS), `trouble` (wrong settings, full disks, everything killed in the middle), `harm` (a second VPS, a wrong clock, a damaged place, a backup beside busy people, a kill before every command of `backup.sh`), `updates` (cut off at each step, there and back), `outside` (what is reached, slow callers, HTTPS, secrets), and `calls` (the media server: ways in, older installations, without it). What the stages share is in `scripts/deploy_stage.py`; `scripts/deploy_kills.sh` runs inside of a container |
| `compose.yml` | PostgreSQL and a mailbox for development |
| `Dockerfile` | The image of the server and that of the backups. Built from the root of the repository. `Dockerfile.dockerignore` names the only files that get in |
| `deploy/` | The server on a VPS: `inupm` (every command), `compose.yml`, `Caddyfile`, `backup.sh`, `.env.example`. Sections 65 to 70 of `docs/ARCHITECTURE.md` say why |
| `docs/INSTALL.md` | The guide for whoever installs it on a VPS |
| `docs/GITHUB.md` | The guide for whoever connects a repository |

May depend by path on `inupm-protocol`, and on `inupm-domain` for pure rules such as `Access::may`. On nothing else in `client-desktop/`.

## Rules

- Every change of a workspace locks its row in `workspace_counters` first, and ends with events and one new `seq`. `workspaces::accept` does this. Nothing writes around it. Invitations and links take the same lock but make no events, because only managers may know of them. Joining does both.
- Every command checks the rights itself, on the server. Missing, deleted, taken, and forbidden get the same answer.
- Every query names the `workspace_id`.
- `Quote.source`, `Conversation.project`, and whatever else a record says about another scope is left out if the reader does not see that scope.
- An event never holds content. Invitations, links, and addresses are no events and no records: only managers get them, on request.
- Nothing before the right code or the answer of Google looks whether an account exists.
- In clear stand only the addresses of accounts and of invitations. Every other address and every IP is keyed, and every secret is a hash.
- SQL goes through `sqlx::query` and `query_as` with bound parameters, not through the checked macros. Every query is reached by a test.
- Use nothing that only PostgreSQL 18 has. 17 is needed, for the collation `pg_c_utf8`.
- Logs hold IDs, kinds, counts, and durations. Never a text, a name, a code, a token, or an address, and never the query of a path.
- Nothing records when someone was last active. Who is there and who writes is known only to the sender of the workspace.
- Channels are bounded, network calls have a timeout, and every task has an owner that holds its `JoinHandle`.
- Ask before adding a dependency. Approved, and added when first used: `tower-http`, `serde`, `hmac`, `sha2`, `getrandom`, `reqwest`, `lettre`, `object_store`. `futures-core` is there only for the trait `Stream`, which axum and `object_store` ask for.

## Run

| Variable | Meaning |
| --- | --- |
| `DATABASE_URL` | PostgreSQL. Needed |
| `INUPM_LISTEN` | Address and port. `127.0.0.1:8787` without it |
| `INUPM_DB_CONNECTIONS` | To the database, at most. 10 without it |
| `RUST_LOG` | `info` without it |
| `INUPM_SECRET` | The key of every keyed hash. Needed |
| `INUPM_PUBLIC_URL` | Where people reach the server. Needed |
| `INUPM_SMTP_URL`, `INUPM_MAIL_FROM` | How mails go out. Needed |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | Both or neither. `docs/GOOGLE.md` |
| `INUPM_ADMIN_MAIL` | Who `notify` writes to. Only the backups of a VPS need it |
| `INUPM_BEHIND_PROXY` | `true` if a proxy in front tells who calls |
| `INUPM_FILES` | The folder of the files. `files` here without it. Back it up after the database |
| `INUPM_FILES_QUOTA_GB`, `INUPM_FILES_KEEP_FREE_GB` | GiB for each workspace, and GiB that stay free on the disk. 10 and 2 without them |
| `INUPM_LIVEKIT_URL`, `INUPM_LIVEKIT_KEY`, `INUPM_LIVEKIT_SECRET` | The LiveKit of the calls. All or none: without them nobody calls |
| `INUPM_LIVEKIT_PUBLIC_URL` | Where the applications reach it, if not through this server |

`.env.example` explains each of them. `dev-seed` needs only the first. The exact rules are in sections 19 and 28 of `docs/ARCHITECTURE.md`.

```bash
docker compose up -d
cp .env.example .env   # once, then fill it in
set -a; . ./.env; set +a
cargo run -- dev-seed
cargo run
```

On a VPS all of this comes from `deploy/.env`. `inupm-server healthy` asks the server on `INUPM_LISTEN` whether it can work, `schema` prints the newest migration it knows, and `settings server` or `settings notify` says whether the environment makes sense for either.

Migrations run at the start. `dev-seed` prints one line per person: name, workspace, member, token.

A new version of a foreign image is a new tag and digest in `Dockerfile` and `deploy/compose.yml`. `docker buildx imagetools inspect IMAGE` shows the digest. PostgreSQL stands in both and must be the same.

## Checks

`#[sqlx::test]` makes a database for each test on the server in `DATABASE_URL`, whose user must be allowed to create databases. Mails go to the mailbox of `compose.yml`, or to the one in `TEST_SMTP_URL` and `TEST_MAILBOX_URL`. Nothing reaches the real Google. `tests/calls.rs`, `tests/call_attacks.rs`, and `tests/meetings.rs` need the LiveKit of `compose.yml`, or the one in `TEST_LIVEKIT_URL` with the same key. No server may use it meanwhile, because each deletes the rooms that it does not know.

```bash
export DATABASE_URL=postgres://inupm:inupm@127.0.0.1:5432/inupm
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Four tests only run when asked for: `how_long_it_takes_with_much_to_look_through` measures the search, `how_much_five_thousand_tasks_cost` measures tasks, `how_much_one_member_makes_in_a_minute` measures a flood of items (`FLOOD` is `calls`, `replies`, `reactions`, or `tasks`), and `a_write_that_does_not_fit_leaves_nothing` fills the small disk in `TEST_SMALL_DISK`.

How fast it is with many people, against a release build and an empty database that is thrown away afterwards. It ends with 1 if 95 of 100 arrivals took longer than 150 ms, or if any is missing:

```bash
scripts/load.py http://127.0.0.1:8787 --sql "psql postgres://..." --pid <of the server>
```

After a change of what goes over the wire, also both applications against the server:

```bash
cargo build && (cd ../client-desktop && cargo build --features inupm/driver)
scripts/two_apps.py /tmp/two-apps
scripts/accounts.py /tmp/accounts   # also needs the mailbox
scripts/chat.py /tmp/chat           # or one stage: scripts/chat.py /tmp/chat past
scripts/tasks.py /tmp/tasks         # or one stage: scripts/tasks.py /tmp/tasks panel
scripts/inbox.py /tmp/inbox         # or one stage: scripts/inbox.py /tmp/inbox own
scripts/github.py /tmp/github
# cargo test in client-desktop builds the application without the driver: build it again first
scripts/calls.py /tmp/calls         # or one stage: scripts/calls.py /tmp/calls breaks
```

After a change in `deploy/`, `Dockerfile`, or the migrations, the same as on a VPS. It takes about a quarter of an hour, needs Docker with `axllent/mailpit`, and has names, volumes, and an `.env` of its own:

```bash
scripts/deploy.py /tmp/deploy       # or one stage: scripts/deploy.py /tmp/deploy trouble
```
