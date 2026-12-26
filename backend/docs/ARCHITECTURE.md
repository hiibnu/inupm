# How a shared workspace works

The contract between `backend/` and `client-desktop/`. The types are in `client-desktop/crates/protocol`, the tables in `migrations/`. If the code and this document disagree, one of them has a bug: fix it in the same change.

"Must" is tested. Sections 2 to 5 bind the server, 6 to 10 the application, 1 and 11 both.

## 1. The model

- **One process, one database.** A workspace is one sequence of accepted batches, numbered by `seq` from 1 on.
- **The server decides.** The application shows its guess at once and corrects it.
- **Screen = base + queue.** The base is the last known copy of the server. The queue holds what this person changed and the base does not hold yet.
- **The last one to arrive wins**, per field. Different fields never overwrite each other.

| Word | Meaning |
| --- | --- |
| batch | what one action of a person changes, accepted or refused as a whole |
| record | one thing with an ID as one reader sees it, always complete |
| scope | what someone sees as a whole or not at all: the workspace, a conversation, a project |
| cursor | the `seq` up to which the base of a reader is complete |
| epoch | one history of the database |

### Who sees a scope

`V(R)` is the set of scopes of reader R, an active member.

| Scope | R sees it if |
| --- | --- |
| workspace | always. Holds the workspace and all members, also those who left |
| conversation | R is in it, or it is not private and R is no guest |
| project with a keeper | R is the keeper |
| project without a keeper | R is no guest, or R is in any conversation linked to it |

No role gives access to a private channel or a private project, not even owner. `may_see_open = access is not guest`, as `Permission::SeeOpenPlaces` in the domain.

### IDs

`protocol::ids` has the limits and the mint. Three rules besides:

- The application makes the ID of a message and a task before it sends anything. It saves the state of its mint in the same file as the queue (section 6). In a server workspace the counters `next_message` and `next_task` are not used, and the check of `next_task` in `saving.rs` goes away. Things without a server keep their local counters.
- The database key is always `(workspace_id, id)`. An ID that is used in another workspace is free here.
- The server uses its own `IdMint` for lines in a conversation. On a collision (`INSERT ... ON CONFLICT DO NOTHING` adds no row) it takes the next one.

Two devices that make an ID in the same millisecond collide once in 16,384 times. The later one is refused as `unavailable`, and its text is kept (section 8). Nothing is ever overwritten.

## 2. Requests

All bodies are JSON. Paths and types are in `protocol::http`.

| Request | Answer |
| --- | --- |
| `GET /healthz` | 204, without a session |
| `GET /v1/session` | `SessionInfo`, active memberships only |
| `GET /v1/workspaces/{id}/snapshot` | `Snapshot` |
| `POST /v1/workspaces/{id}/commands` with `Batch` | `Answer`, status 200 also for a refusal |
| `GET /v1/workspaces/{id}/live` | WebSocket, section 4 |

| Status | `ErrorCode` | When | The application |
| --- | --- | --- | --- |
| 400, 413 | `malformed` | not readable, an ID out of range, no command or more than `BATCH_COMMANDS`, more than `BATCH_BYTES` | treats the batch as refused with `invalid`; it must not block the queue |
| 401 | `signed_out` | no session, a revoked one | stops, keeps everything, says so |
| 404 | `unavailable` | no such workspace, no member of it, no longer active: the same for all | stops, keeps everything, says so |
| 426 | `outdated` | `inupm-protocol` is missing or below what the server supports (now 1) | stops, keeps everything, says so |
| 500, 503 | `failed` | anything else | tries again |

Checked in the order 426, 401, 404, 400. A path that does not exist is 404 as well, and a method that a path does not have is 405 with `malformed`.

**Session.** The token is 32 random bytes as 64 lowercase hex digits, in `Authorization: Bearer`. The table holds the SHA-256 of the 32 bytes. Revoked means `revoked_at` is set. Nothing is written when a session is used.

**Tries again** means: the same request with the same command ID after 1, 2, 4, 8, 16, then every 30 seconds, each shortened by a random part of up to a half. A success resets it. Timeouts: 5 s to connect, 30 s for an answer, 60 s for a snapshot.

**Logs** hold IDs, kinds, counts, and durations. Never a body, a title, a name, a token, or an address. Database errors are logged by code and constraint, because their detail can quote a value.

## 3. A batch on the server

One transaction at `READ COMMITTED`:

1. `SELECT seq FROM workspace_counters WHERE workspace_id = $1 FOR UPDATE`. **Always the first statement**, so there is one lock order and no deadlock. Set `now = clock_timestamp()` after it, once for the whole batch.
2. Read the member of the session again: still active, and with which access. If not, roll back and answer 404.
3. Read `commands` by workspace, member, and command ID. If there is a row, answer with it and end. The rest of the batch is not even looked at.
4. `SAVEPOINT`. Run the commands in order. Each one checks its values, reads its rows, checks the rights, writes, and notes its events. A later command sees what an earlier one wrote.
5. At the first refusal: `ROLLBACK TO SAVEPOINT`, insert the refusal into `commands` with the current `seq`, commit, answer.
6. Without events the `seq` stays. With events: add 1 to the counter, once per batch, and insert the events with that `seq` and `ordinal` from 0.
7. Insert the answer into `commands`, commit, wake the sender (section 4), answer.

If the outcome of the commit is unknown, answer 503. The same batch comes again and step 3 knows.

The answer has the `epoch` of `server_state`. `seq` is the number of this batch, or the current one if it changed nothing or was refused. A repeated batch gets the stored `seq`.

Before step 1 a batch waits in memory for one of the places of its workspace, a third of the connections to the database. Batches that wait for one lock therefore leave connections for every other workspace. Without a place after 25 s the answer is 503, and nothing happened.

Every way to change a workspace takes step 1 first, also `dev-seed`, jobs, and a member who is deactivated.

### Why

| Without | What happens |
| --- | --- |
| a locked counter (a `SEQUENCE` instead) | T1 takes 5, T2 takes 6, T2 commits, a reader gets up to 6, T1 commits. The reader never gets 5 |
| the lock before the dedupe | the same batch arrives twice at once, neither sees the other in `commands`, both run |
| the lock before the rights | Rani is removed from the channel between the check and the insert, and her message still arrives |
| storing a refusal | the answer is lost, the application asks again, and by now it is possible: the person was told nothing, or the wrong thing |
| one `seq` per batch | a reader gets half of an action |

### Events

An event says that a record changed, and who could see it. It never holds content. `before` and `after` are the scope that held the record.

| Happened | before | after |
| --- | --- | --- |
| created or restored | none | its scope |
| changed | its scope | its scope |
| moved | old scope | new scope |
| deleted | its scope | none |

- At most one event per record in a batch: the `before` of the first and the `after` of the last. Created and deleted in one batch leaves none.
- `read_mark`: `record_id` is the conversation, `member_id` the owner. Only the owner ever hears of it.
- `access`: `member_id` may see the scope in `after` differently than before. For every member whom a command can affect, compute `V` before the first such change of the batch and after its last command, and note one `access` event per scope that differs. In step 1 those are the members that `AddToChannel` and `RemoveFromChannel` name. A guest who enters a linked channel also gains its project.

### Commands

`unavailable` is the one answer for missing, deleted, taken, and forbidden. Write each check as one query or one function that returns only yes or no, so the difference cannot leak. `invalid` depends on the command alone and never on the data. A value or command that reads as `Unknown` is `unsupported`. Check `unsupported` and `invalid` first, then `unavailable`.

- **write in C**: R is in C and C is not archived. **post in C**: write, and everyone may post or R is a manager.
- **work in P**: P is in `V(R)` and not archived.
- Texts are cleaned with `limits::clean_title` or `clean_text`, then checked with `limits::fits`, and compared and stored clean.
- "Nothing" means accepted without an event.

| Command | Needs | Does | Events |
| --- | --- | --- | --- |
| `SendMessage` | post in C, the ID is free, body not blank | `position` = `last_position` + 1, author = R, `sent_at` = now | message |
| `EditMessage` | write in its C, R is the author, it is a text, not deleted, body not blank | body, `is_edited`. The same body: nothing | message |
| `DeleteMessage` | write in its C, R is the author, it is a text | `deleted_at`. Deleted already: nothing | message |
| `RestoreMessage` | as delete, and deleted at most 30 days ago | clears `deleted_at`, keeps the position. Not deleted: nothing | message |
| `MarkRead` | R is in C, also if archived | `seen` = the higher one of the old and `min(seen, last_position)`. Not higher: nothing | read_mark |
| `CreateTask` | work in P, the ID is free, stage and owner fit, title not blank, dates possible, `after` fits | `number` = `last_number` + 1, `rank` below, creator = R | task |
| `ChangeTask` | work in its P, not deleted, the value fits | the field. The same value, or `only_if` does not hold: nothing | task |
| `PlaceTask` | work in its P, not deleted, `after` fits | `rank`. In that place already: nothing | task |
| `DeleteTask` | work in its P | `deleted_at`, keeps rank and number. Deleted already: nothing | task |
| `RestoreTask` | work in its P, deleted at most 30 days ago | clears `deleted_at`. Not deleted: nothing | task |
| `AddToChannel` | see below | | conversation, message, read_mark, access |
| `RemoveFromChannel` | see below | | conversation, message, read_mark, access |

- **stage fits**: it is a stage of the same project, and not deleted.
- **owner fits**: an active member, and the keeper if the project is private.
- **after fits**: a task that exists in a project in `V(R)`, also if deleted or archived. The task itself is `invalid`.
- `only_if` for another field than `to` is `invalid`. It compares after cleaning, and before looking whether the new value fits: an undo that comes too late does nothing, whatever it would have set.
- `last_number` and `last_position` never go down, so nothing is numbered twice.

**Rank.** `Rank::between(rank of after, next higher rank)`. Without `after`: `between(None, lowest rank)`. The neighbours are all tasks of the workspace, also deleted ones and those R cannot see; R only learns a number. If there is no room, one statement sets every rank to its place times `Rank::GAP`, with an event for each task that is not deleted, and the calculation runs again. "In that place already" means the next higher rank after `after` is the task itself, or it has the lowest one.

**`AddToChannel`.** No member or more than `ADDED_MEMBERS`: `invalid`. Someone who is no active member: `unavailable`. Double names count once.
- R is in C: C is not archived, R is no guest, and C is open or R is a manager. Whoever is in is passed over; if nobody is left: nothing. The line is `Added` with the new ones.
- R is not in C: only as `[R]`, which is joining. C is open, not archived, and R is no guest. The line is `Joined`. If C has no manager who is still active, R becomes one.
- Each new member gets `place` = `last_place` + 1, and `seen` at the position of the line, so old messages are not unread.

**`RemoveFromChannel`.**
- Someone else: R is a manager, C is not archived, the member is in C. The line is `Removed`.
- R: in C, not archived, and not the last one in a private channel. Only active members count here: someone who left the company can neither lead a channel nor open it. If no other manager is left, the remaining member with the lowest `place` becomes one, with the line `Manager` before the line `Left`.

The author of every line is R. Every member in the command gets a `read_mark` event: the row is new or gone.

## 4. Delivery

### One reader, from A to B

One transaction, `REPEATABLE READ, READ ONLY`. Its first statement reads the counter: `B = seq`. Every writer changes data and counter in one commit under one lock, so this transaction sees the workspace **exactly as it was at B**. Events after A are read from the same picture.

`V` is `V(R)` at B. `E` are the events with A < `seq` <= B.

1. **Scopes.** For each scope with an `access` event for R in `E`: not in `V`, add it to `lost`. In `V`, add it to `gained` with everything in it.
2. **Records.** For each different record in the other events of `E`, leaving out read marks of others: load it at B.
   - It is there, and its scope is in `V`: add it to `records`, unless that scope is in `gained`.
   - Otherwise, if the `before` or `after` of any of its events in `E` is in `V` and not in `gained`: add its key to `removed`. What was gained replaces everything the reader had of it, and that something was deleted before they came is a secret.
   - Otherwise say nothing. Its existence is a secret.
3. Send `Delivery { from: A, to: B, .. }`, **also if it is empty**.

`Conversation.project` is only filled in if the project is in `V`.

### Why

| Case | What makes it right |
| --- | --- |
| All events of a stretch were hidden | the empty delivery. Without it the reader cannot tell "nothing for me" from "something was lost" |
| Removed at 5, message at 6, reader at 4 | the content is read at B with the rights at B, so the message is not sent, also if the event was written while R could see it |
| Removed at 5, added at 7, reader offline since 4 | `access` events in `E` and the scope in `V`: gained, all of it. Comparing only the first and last rights would miss what was hidden in between |
| Added at 5, reader offline since 4, channel full of old messages | gained brings all, although `E` has no event for the old messages |
| A task moves into a private project | `before` is in `V`, the record is not: removed |
| A task in a private project changes | neither is in `V`: silence |
| `lost` before `records` | a task that moved from a lost project into a visible one is dropped with the old and comes back with the new |

### The sender

One task per workspace that has connections. It owns the list of connections, each with its reader, its cursor, and a queue of at most 16 frames and 8 MiB. A larger frame waits alone. It wakes (`tokio::sync::Notify`) after every attempt to run a batch, also a failed one, because an error can hide a commit that went through, and when a connection arrives or ends. The number itself is only ever read from the database. A batch runs in its own task, so it still wakes the sender if the application hangs up.

A pass: open one transaction as above, read B, group the connections with a cursor below B by cursor, read `E` and the records once per group, filter per reader, `try_send`, set the cursor to B. **A new connection is just one with an older cursor.** There is no second way to catch up, so there is no gap between catching up and living on.

- A full queue: forget the connection. It still passes on what is in the queue, which has no hole, then says `ComeBack`. Never wait for one reader.
- A pass also reads which members are active. One who is not: `Goodbye { Removed }`.
- A failed pass changes no cursor. Try again after a second.

### The connection

1. The application connects with the headers of every request. 401, 404, and 426 are answered before the upgrade, and so is 503 for a member who has 32 connections open.
2. It sends `Start` with the epoch and the cursor of its saved copy, within 10 seconds.
3. The server looks again whether the reader is active, because time passed since the door. If not: `Goodbye { Removed }` without a `Hello`. Otherwise it answers `Hello`. `resume` is `reload` if the epoch differs, the cursor is above `seq` or below `forgotten_seq`, or more than 5,000 events wait. After `reload` the server closes, and the application loads a snapshot and connects again.
4. After `continue` come the deliveries.

A `Start` with a protocol the server does not support: `Goodbye { Outdated }`. The server pings every 20 seconds. Both sides give up on a connection that was silent for 60. The server reads at most 64 KiB per frame, the application at least 64 MiB. In `tungstenite` that means raising `max_frame_size` too, which is 16 MiB without it. A server that shuts down says `ComeBack` to all.

## 5. Snapshot and epoch

**Snapshot.** The same kind of transaction: epoch, `seq`, `V(R)`, and all of each scope. It is a delivery in which everything was gained. The order of records means nothing. Step 1 sends every message; windows of 50 come in step 3.

Reading `seq` in one transaction and the rows in another would be wrong in both orders: `seq` first repeats changes, which is harmless, and rows first loses them for good.

**Epoch.** After a backup of 100 was restored while readers were at 120, the server gives out 101 to 120 again for other changes. A reader at 120 would miss them. So restoring ends with a new epoch, while the server is stopped:

```sql
UPDATE server_state SET epoch = decode(replace(gen_random_uuid()::text, '-', ''), 'hex');
```

A cursor above `seq` in the same epoch means that someone forgot this. It is handled the same way.

**Keeping.** Events for 30 days: the server looks for older ones at the start and every hour. Deleting them sets `forgotten_seq` in the same transaction, under the lock. `commands` are not deleted yet. Whenever they are, it must be long after the events, because a queue can wait on a computer that is off.

## 6. What the application holds

Pure code in `client-desktop/crates/domain/src/sync/`. Network and files are in `crates/app/src/remote/`.

```text
server, workspace, me     which copy this is
records                   protocol::RECORDS of the application that wrote it
epoch, cursor             from the last snapshot and the last delivery
capabilities
base                      records by key
queue                     entries in order: a batch, when it was made, and waiting | accepted(seq)
bin                       records this person deleted, to show them again at once
own                       the last own change per task field: before, after
mint                      IdMint
unsent                    texts of refused batches, until the person lets go of them
```

`view` = base, then every batch of the queue applied in order. `screen` = the `Workspace` that views read.

**The one invariant:** after every step below, `read(screen) == view`, where `read` takes only the fields in section 7. Every step is one update of the entity, with no way for a view to run in between.

### Applying a batch to a view

| Command | Effect |
| --- | --- |
| `SendMessage` | a message at the end, without a position, by me, sent at the time it was written. Shown as sending |
| `EditMessage`, `ChangeTask` | the field. With `only_if`: only if the view holds that value |
| `DeleteMessage`, `DeleteTask` | takes the record out, and keeps it aside for a restore in the same queue |
| `RestoreMessage`, `RestoreTask` | from aside, else from `bin`, at its position or rank |
| `MarkRead` | the higher `seen` |
| `CreateTask` | a task after `after`, or first. Its number is a guess: the highest known one in the project plus 1 |
| `PlaceTask` | moves it after `after`, or first |
| `AddToChannel`, `RemoveFromChannel` | the list of members. No line and no manager: the server decides those |

Order of messages: by `position`, then those without one in the order of the queue. Order of tasks: by `rank`, then the moves of the queue. A command whose record or `after` is not in the view does nothing, except that a new task then stands first. A message or a task that the base has already is not added again: the delivery can come before the answer.

### Steps

Each step starts with a **diff** (section 7), because whatever is not in the queue yet would be overwritten.

- **Someone changed something** (the entity notifies): diff. Differences become one batch at the end of the queue, and the view follows. Then save, then send.
- **An answer.** Accepted, and its `seq` is at most the cursor: remove the entry. Accepted otherwise: mark it `accepted(seq)` and keep it applied. Refused: section 8. An answer with another epoch than ours: ignore it and reload.
- **A delivery.** Only if `from` is the cursor; otherwise connect again. Apply its fields in order to the base, set the cursor, remove entries with `accepted(seq)` up to the cursor, compute the view, write the difference to the screen.
- **A snapshot.** Replaces base, epoch, cursor, and capabilities. **The same epoch:** remove entries accepted up to its `seq`. **Another epoch:** turn every `accepted` entry back into `waiting`, because the backup may not hold it. If it does, the server knows the ID.
- **Records of `Unknown` kind, scope, or key** are skipped. If `records` in the file differs from `protocol::RECORDS`, load a snapshot first.

| Without | What happens |
| --- | --- |
| comparing with the view instead of the base | the next notify finds the unsent change again and sends it twice |
| keeping an accepted entry until the cursor passes it | the answer comes before the delivery, and the change disappears for a moment |
| the diff before a delivery | a change made in the same moment is overwritten and never sent |
| moving the cursor by the answer | the answer to my 7 comes, and 6 by someone else is skipped |

### Sending

One batch at a time: the first `waiting` one, over HTTPS, with the same ID until there is an answer. The next one only after it. So only the first one can ever have reached the server, and all others may still be changed or dropped here. Batches are never merged, so correcting a message that still waits is a second command, and the message counts as edited.

A batch above the limits of `protocol::limits` is cut into several in order.

### Files

- **One file per copy**, `sync/{server}-{workspace}-{me}.json` in the data folder, where `{server}` is the FNV-1a of the address as 16 hex digits. It holds everything above. Written as a whole: a temporary file, `fsync`, rename. Readable only by the user. No token in it.
- **Save before send.** A batch leaves only after a save that holds it succeeded. If saving fails, nothing is sent, and the person is told as today.
- **The sync file goes first**, then the workspace file, always. The workspace file may lag behind and never leads.
- **At start the sync file wins.** Read the state, compute the view, write it into the workspace, and only then begin to compare. Never compare a workspace file with a view.
- A delivery alone may wait up to a second to be saved. An older state is still a true one: the cursor in it is older as well.

| The application dies | At the next start |
| --- | --- |
| before the sync file was written | the last moment is lost, as with every save. Nothing was sent |
| between the two files | the queue has the change, the workspace file does not: the view brings it back |
| after sending, before the answer | the entry still waits, goes out again, and gets the first answer |
| after the answer, before the save | the same |

If the workspace file led and were compared, a change that is only in the queue would look like the person had taken it back.

An unreadable sync file is moved aside and not deleted, and the copy is loaded again.

### Replacing the workspace

A screen carries a mark that `write` sets when a copy is attached: a random number that is not stored (`except` in `stored!`). The diff only runs if the mark is the one of the attached copy. Whatever replaces the whole value (switching, importing, sample data) brings another mark or none, so it sends nothing without anyone having to remember it. Coming back to a server workspace attaches it again: state, view, write, compare.

The local ID of a server workspace is its server ID, from 2^31 on. New local workspaces must take the highest ID **below 2^31** plus 1.

## 7. Diff and write, field by field

The diff compares `read(screen)` with the view, never with the base. What it cannot express, it puts back: afterwards `write(view)` runs for every record that still differs.

| In the application | In the view | Diff |
| --- | --- | --- |
| new message in a channel by me, a text | none | `SendMessage` |
| the same, and its ID is in `bin` or aside | | `RestoreMessage` |
| `Message.body` | `content.body` | `EditMessage` |
| message is gone | there | `DeleteMessage`, and into `bin` |
| `first_unread` went from something to nothing, `is_kept_unread` is false | unread | `MarkRead` with the highest position in the base |
| new task | none | `CreateTask` with everything, `after` = the one before it on screen |
| the same, and its ID is in `bin` or aside | | `RestoreTask`, and **no field of the old clone** |
| `title`, `description`, `priority`, `owner` | the field | `ChangeTask`, one per field |
| `stage` | `stage` | `ChangeTask`. `status` is derived from it |
| `start`, `due` | `dates` | one `ChangeTask` with both |
| `task_order`, only tasks in both | rank and moves | `PlaceTask` for the fewest tasks that explain it (all but a longest increasing run), from the top down, each after the one before it on screen |
| task is gone | there | `DeleteTask`, and into `bin` |
| `Conversation.members` | `members` | one `AddToChannel` with all new ones, one `RemoveFromChannel` each |

Order in a batch: create from the top of the screen down, restore, change, place, delete; messages after tasks, members last.

A record that left the view because of a delivery is gone from both sides, so it is no deletion.

**Read only, put back if changed:** the name of the workspace; members; name, description, posting, project, privacy, archive, and managers of a conversation; projects and stages; author, time, and lines of messages.

**Derived, never sent, never compared:** `number`, `key`, `status`, `is_edited`, `delivery`, `history`, lines about the conversation (`Message.event`), `Message.task`, `shared`, the inbox, the audit, all ledgers, all counters. Lines that the domain wrote for itself are removed by the write that follows the diff; the server sends the real ones.

**Of this device, left alone:** drafts, sections, stars, muting, tabs, kept-unread marks, saved messages, recent searches.

### Write

| Field | From the record |
| --- | --- |
| `Moment` of a time | `floor(unix_millis / 60000) + utc_offset_minutes - 20727 * 1440`, at least 0 |
| day in the application | `day - 20727`, at least 0 (`Day::FIRST_IN_APP`) |
| `Due` | with a minute: `Due::at`. Without: `Due::on` |
| `delivery` | `Sending` while in the queue, else `Sent`. Never `Failed` |
| `first_unread` | the first text with a position above `seen` by someone else, only if I am in the channel. Left alone while `is_kept_unread` |
| `key` | prefix, dash, number |
| `status` | kind of the stage |
| `Member.look`, presence | from the ID, and `Open`: the server has none yet |
| members with `is_active: false` | `former_members` |
| history of a task | one entry `Created`, by and at from the record |
| `Unknown` values | as said at each enum in `protocol::records`. Compared after this step, so they are never sent back |

The clock of a server workspace is the real time in the zone of the workspace.

Only records that differ between the old and the new view are written, so everything else on screen keeps its place. In step 1 a server workspace runs none of these: sample colleagues, rules, scheduled messages, repeats, due reminders.

**Capabilities.** A server workspace hides every entrance to something whose `Capability` is not in the list, including menus, shortcuts, slash commands, and pages. The list of the last `Hello` or snapshot counts. Local and sample workspaces are not touched.

## 8. Refused

1. Remove the entry.
2. **Take along what depends on it:** every later batch that names a message or a task which a removed batch created, and so on from there. A task that only stands `after` a refused one stays, with the `after` of that `CreateTask` instead. Those batches never left this computer, so they may change.
3. Everything else stays. Whether it still makes sense is for the server to say.
4. Compute the view and write it. The screen is back at the version of the server.
5. Texts of removed `SendMessage`, `EditMessage`, `CreateTask`, and `ChangeTask` (title, description) go into `unsent`, in the same save that removes the entry.
6. Tell the person once per refusal: what it was, and a way to get the text back. A refused `MarkRead` alone is dropped silently.

Example: offline, Rani makes a task, renames it, and sends a message. The project was archived meanwhile. `CreateTask` is refused, the rename goes with it, both texts are kept, and the message is sent.

## 9. Undo

Undo is a normal change of the screen that the diff sends. Two cases need care.

**Someone else changed it, and the application knows.** Members of a channel are taken back through `chat_log`. So the write must `note` every remote change of a fact that the ledger knows (`Member`, `Manager`), but only if the screen held something else. Then `Ledger::outcome` finds the newer change and leaves it. The echo of an own change is no change and is not noted. A refusal that rolls the screen back is noted too.

**Someone else changed it, and the application does not know yet.** When a change of a task field goes back exactly (`own` has before → after, and now after → before), the diff sets `only_if` to `after`. The server then changes it only if nobody did in between, and accepts it either way.

```text
Rani:   High -> Urgent (5)
Dewi:                        Urgent -> Normal (6)
Rani, before 6 reached her:  Urgent -> High, only if Urgent: still Normal, no new number
```

`own` forgets a field when a delivery brings another value for it. An undo that arrives after that is a change the person makes with the new value in front of them.

**Deleted things** come back with `Restore...`, which has no content: the server puts back what it has, also changes that others made right before the deletion. The old clone in the notice is never sent. If a colleague restores or deletes at the same time, the second one changes nothing.

## 10. Order of work when connecting

1. Read the state, compute the view, write it, start comparing. The person can work now, also without a network.
2. No state, or another `RECORDS`: load a snapshot. Until the first one ever arrives there is no workspace to show.
3. Connect, `Start`, handle `Hello`.
4. Send the queue while connected.

Server: `INUPM_SERVER`, such as `http://127.0.0.1:8787`, and `INUPM_TOKEN`, only read in debug builds. The first membership of `GET /v1/session` is opened. An address without TLS is refused unless it is a loopback address.

## 11. Development data

`inupm-server dev-seed` exists only in debug builds. It brings the database up to date and adds, each time, two new companies:

| Company | People | Channels | Projects |
| --- | --- | --- | --- |
| Rakit | Rani (owner), Dewi (member), Budi (member) | `umum`, open, all three, managed by Rani; `keuangan`, private, Rani and Dewi, managed by Rani | `Gudang` (`GD`), shared; `Pribadi` (`PR`), kept by Rani |
| Lain | Sari (owner) | `umum`, open, Sari | `Lain` (`LN`), shared |

Every project has the five standard stages with the IDs `project * 10 + kind` (0 not started, 1 in progress, 2 in review, 3 blocked, 4 done) in the order not started, in progress, in review, blocked, done. It prints one line per person: name, workspace ID, member ID, token, separated by one space.

## 12. Known limits

- The last change to arrive wins, also in a long description, and also if it was written offline long before.
- One slow query of one workspace delays only that workspace. Batches of one workspace run one after the other.
- A revoked session closes its connection in step 2. Until then it only fails at the next request.
- A snapshot and a gained scope come in one piece. A delivery above 64 MiB cannot be read by the application, which would then try again for ever. Windows of messages in step 3 end this.
- Several workspaces that are stuck at the same time can still use up the connections to the database, because each may take a third.
- The number of requests at once has no limit, nor has the number of snapshots that wait to be read by a slow network. The proxy in front must limit both, for each address.
- Whoever sends something with an ID learns whether that ID is free, also if it is used where they cannot look. They learn nothing else about it.
- Answers are the same for hidden and missing things. The time they take is not equalised.
