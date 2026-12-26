# How a shared workspace works

The contract between `backend/` and `client-desktop/`. The types are in `client-desktop/crates/protocol`, the tables in `migrations/`. If the code and this document disagree, one of them has a bug: fix it in the same change.

"Must" is tested. Sections 2 to 5 bind the server, 6 to 10 the application, 1 and 11 both. Sections 13 to 17 are about people and how they get in, and 18 about what the application does with that.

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
| `GET /v1/session` | `SessionInfo`: active memberships only, the account, and the invitations that wait for its address |
| `GET /v1/workspaces/{id}/snapshot` | `Snapshot` |
| `POST /v1/workspaces/{id}/commands` with `Batch` | `Answer`, status 200 also for a refusal |
| `GET /v1/workspaces/{id}/live` | WebSocket, section 4 |
| signing in and out | sections 13 to 15 |
| making a workspace, invitations | sections 16 and 17 |

| Status | `ErrorCode` | When | The application |
| --- | --- | --- | --- |
| 400, 413 | `malformed` | not readable, an ID out of range, no command or more than `BATCH_COMMANDS`, more than `BATCH_BYTES` | treats the batch as refused with `invalid`; it must not block the queue |
| 401 | `signed_out` | no session, a revoked one, one past its time | stops, keeps everything, says so |
| 404 | `unavailable` | no such workspace, no member of it, no longer active: the same for all. Also an invitation that is not there or not for this person, and a request that only managers may make | stops, keeps everything, says so. For a request about people: says that it is not possible any more |
| 426 | `outdated` | `inupm-protocol` is missing or below what the server supports (now 1) | stops, keeps everything, says so |
| 429 | `too_many`, with `wait` in seconds, or without it if time does not help | a limit of sections 13 to 17. Which one is not told | says when to try again. Never tries by itself |
| 500, 503 | `failed` | anything else | tries again. For a request of sections 13 to 17: says so, and the person tries again |

Checked in the order 426, 401, 404, 400, 429. A path that does not exist is 404 as well, and a method that a path does not have is 405 with `malformed`.

Every answer has `Cache-Control: no-store`.

**Session.** The token is 32 random bytes as 64 lowercase hex digits, in `Authorization: Bearer`. The table holds the SHA-256 of the 32 bytes. It opens nothing once `revoked_at` is set or `expires_at` is past (section 15). Nothing is written when a session is used.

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

Every way to change a workspace takes step 1 first, also `dev-seed`, jobs, a member who is deactivated, and the requests of sections 16 and 17.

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
- `access`: `member_id` may see the scope in `after` differently than before. For every member whom a command can affect, compute `V` before the first such change of the batch and after its last command, and note one `access` event per scope that differs. Those are the members that `AddToChannel` and `RemoveFromChannel` name, with the scopes of the command, and the one that `SetAccess`, `DeactivateMember` and `RestoreMember` name, with every scope of the workspace, `Scope::Workspace` included. Someone who is not active sees nothing. A guest who enters a linked channel also gains its project.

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
| `RenameWorkspace` | R is owner or admin, name not blank, at most `WORKSPACE_NAME` | the name. The same: nothing | workspace |
| `ChangeProfile` | name not blank and at most `PERSON_NAME`, job at most `JOB` | the field of R, a name also in `accounts.name`. The same: nothing | member |
| `SetAccess` | section 16 | | member, access |
| `DeactivateMember` | section 16 | | member, conversation, message, read_mark, access |
| `RestoreMember` | section 16 | | member, access |

- **stage fits**: it is a stage of the same project, and not deleted.
- **owner fits**: an active member, and the keeper if the project is private.
- **after fits**: a task that exists in a project in `V(R)`, also if deleted or archived. The task itself is `invalid`.
- `only_if` for another field than `to` is `invalid`. It compares after cleaning, and before looking whether the new value fits: an undo that comes too late does nothing, whatever it would have set.
- The rights of R are those after the commands before in the same batch. After R left with `DeactivateMember`, every further command is `unavailable`, so the batch is refused.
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
- A pass also reads, for **all** connections and also without anything new, which members are active and which sessions still open something. No longer active: `Goodbye { Removed }`. Session over: `Goodbye { SignedOut }`. This comes before any delivery of the pass. So signing out only has to commit and then wake the senders of the workspaces of the account (section 15).
- A failed pass changes no cursor. Try again after a second.

### The connection

1. The application connects with the headers of every request. 401, 404, and 426 are answered before the upgrade, and so is 503 for a member who has 32 connections open.
2. It sends `Start` with the epoch and the cursor of its saved copy, within 10 seconds.
3. The server looks again whether the session counts and the reader is active, because time passed since the door. If not: `Goodbye { SignedOut }` or `Goodbye { Removed }` without a `Hello`. Otherwise it answers `Hello`. `resume` is `reload` if the epoch differs, the cursor is above `seq` or below `forgotten_seq`, or more than 5,000 events wait. After `reload` the server closes, and the application loads a snapshot and connects again.
4. After `continue` come the deliveries.

A `Start` with a protocol the server does not support: `Goodbye { Outdated }`. A connection also ends by itself at the `expires_at` of its session, with `SignedOut`. The server pings every 20 seconds. Both sides give up on a connection that was silent for 60. The server reads at most 64 KiB per frame, the application at least 64 MiB. In `tungstenite` that means raising `max_frame_size` too, which is 16 MiB without it. A server that shuts down says `ComeBack` to all.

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
| `RenameWorkspace`, `ChangeProfile` | the field |
| `SetAccess`, `DeactivateMember`, `RestoreMember` | nothing. The row says that it waits (section 18), because nobody may believe that someone is out before the server says so |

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

**Not compared but asked for** (section 18, wishes): the name of the workspace, one's own name and job, access, deactivating and bringing back.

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

Server: `INUPM_SERVER`, such as `http://127.0.0.1:8787`, only read in debug builds. A release build has the address that `INUPM_SERVER` had when it was compiled, or none. `INUPM_TOKEN`, also only in debug builds, is a session for scripts: then nobody signs in, the first membership of `GET /v1/session` is opened, and nothing about an account is kept. An address without TLS is refused unless it is a loopback address.

## 11. Development data

`inupm-server dev-seed` exists only in debug builds. It brings the database up to date and adds, each time, two new companies:

| Company | People | Channels | Projects |
| --- | --- | --- | --- |
| Rakit | Rani (owner), Dewi (member), Budi (member) | `umum`, open, all three, managed by Rani; `keuangan`, private, Rani and Dewi, managed by Rani | `Gudang` (`GD`), shared; `Pribadi` (`PR`), kept by Rani |
| Lain | Sari (owner) | `umum`, open, Sari | `Lain` (`LN`), shared |

Every project has the five standard stages with the IDs `project * 10 + kind` (0 not started, 1 in progress, 2 in review, 3 blocked, 4 done) in the order not started, in progress, in review, blocked, done. It prints one line per person: name, workspace ID, member ID, token, separated by one space.

The address of a person is their name in small letters at `{workspace ID}.test`, such as `rani@2147483648.test`. So signing in with a code works for them too, and the code is in the mailbox of `compose.yml`.

## 12. Known limits

- The last change to arrive wins, also in a long description, and also if it was written offline long before.
- One slow query of one workspace delays only that workspace. Batches of one workspace run one after the other.
- A snapshot and a gained scope come in one piece. A delivery above 64 MiB cannot be read by the application, which would then try again for ever. Windows of messages in step 3 end this.
- Several workspaces that are stuck at the same time can still use up the connections to the database, because each may take a third.
- The number of requests at once has no limit, nor has the number of snapshots that wait to be read by a slow network. The proxy in front must limit both, for each address. The server itself only ends a connection that takes nothing from it for 75 s: one that never asks, sends a request letter by letter, or does not read its answer. The first byte after an answer gets the 75 s anew, so a request (50 s at most) on an old connection is not cut. A proxy should keep unused connections to the server for less than that.
- Whoever sends something with an ID learns whether that ID is free, also if it is used where they cannot look. They learn nothing else about it.
- Answers are the same for hidden and missing things. The time they take is not equalised.
- A batch that passed the door just before its session was revoked is still accepted. It counts as sent before.
- Whoever asks for many codes for an address from three places can keep its owner from getting one until midnight UTC. Google still works, and so does every open session.
- People behind one address of an office share the limits of that address.
- A list of invitations is not live. Another manager sees a change within 30 seconds.
- The numbers of invitations count for the whole server. A manager who compares two of them learns how many were made in between, by anyone.

## 13. Signing in with a code

Types in `protocol::sign_in`. All bodies of sections 13 to 17 are at most 16 KiB.

**What stands where.** `K(label, parts)` is HMAC-SHA256 with `INUPM_SECRET` over the label, a zero byte, and each part after its length as 4 bytes. `H` is SHA-256. Every secret is 32 bytes of the operating system.

| Value | Kept as |
| --- | --- |
| secret of an attempt, state, one-time code, verifier of the application, session, token of an invitation | `H` |
| the code | `K("code", secret, code)`: worth nothing without the secret, which is only in the application |
| an address that asks for a code | `K("email", address)`. The application says the address again with the code |
| an address in a limit, an IP | `K("limit", kind, value)`. IPv6 is cut to its first 64 bits (a home), and also to 48 (a network), see the limits |
| the address of an account, and of an invitation | **in clear.** The first finds the account and its invitations and is written to. The second is shown to managers and written to |

An address is always what `limits::clean_email` returns. Nothing else is ever compared, stored, or mailed to.

| Request | Checks in order | Does | Answer |
| --- | --- | --- | --- |
| `GET /v1/sign-in` | 426 | | `Ways`. `google` is false without `GOOGLE_CLIENT_ID` |
| `POST /v1/sign-in/code` | 426; 400 for no address; with `again`: the attempt counts (below), else 429 with the seconds left of 30; the limits, 429 | makes or renews the attempt, commits, then mails | `CodeSent`. 503 if the mail does not go out within 10 s |
| `POST /v1/sign-in/code/check` | 426; 400 for no address or not six digits | below | `CodeOutcome`, always status 200 |

**`again`.** `SELECT ... FOR UPDATE` by the hash of the secret and the address.
- It is there, not used, fewer than 5 wrong tries, sent at least 30 s ago: the same row gets a new `code_mac`, `sent_at`, and `expires_at`. `wrong_tries` stays. The code before is worth nothing from now on. The answer names the same secret.
- Sent less than 30 s ago: 429, nothing changes.
- Anything else (unknown, void, used, another address): a new attempt, as without `again`. So a void attempt never comes back to life, and how often someone begins anew is bounded by the limits.

**Check.** One transaction, the first statement is `SELECT ... FOR UPDATE` by the hash of the secret:
1. No row, or another address: `Expired`.
2. Used, or 5 wrong tries: `Void`.
3. Past `expires_at`: `Expired`.
4. Wrong, compared in constant time: `wrong_tries` + 1. `Wrong { left }`, or `Void` if none is left.
5. Right: set `used_at`, find or make the account (`INSERT ... ON CONFLICT (email) DO NOTHING`, then `SELECT`), insert the session, commit. `SignedIn` with the token and the same `SessionInfo` as `GET /v1/session`.

**Known or not.** Nothing before step 5 looks at `accounts`: an address without an account gets the same mail by the same statements, and an account at the right code. So words, status, and time are the same because there is only one way, not because two were made alike.

| Limit a day (UTC) | Most |
| --- | --- |
| codes for one address from one IP, for IPv6 from one network of 48 bits | 6 |
| codes for one mailbox | 15 |
| codes from one IP | 60 |
| codes from one network of IPv6 | 600 |
| codes in all | 5,000 |

**A mailbox** in a limit is the address without `+` and what follows, and for Gmail also without dots and with one name of its two hosts. It is only counted with: `dewi+a@` and `dewi@` stay two accounts, but do not fill one mailbox twice as fast.

A limit is one statement per row, in the order of the table, in the transaction of the attempt: `INSERT INTO daily_counts ... ON CONFLICT DO UPDATE SET count = daily_counts.count + 1 WHERE daily_counts.count < $most RETURNING count`. No row back: roll all of it back, 429, `wait` until midnight UTC. A failed mail still counts, or a broken mailbox would be asked without end. 15 codes with 5 tries each are 75 guesses out of a million for an address and a day.

**The mail.** Plain text in the language of the request, from `INUPM_MAIL_FROM`, through lettre, 10 s for all of it, after the commit and without a connection to the database. It holds the code, that it counts for 10 minutes, and that one can ignore it. No link, and no code in the subject.

| Race | Why it is right |
| --- | --- |
| the right code twice at once | the row lock. The second one finds `used_at` and gets `Void`, so there is one session |
| five wrong tries at once | the row lock counts them one by one. The database refuses a sixth |
| a check while a new code is asked for | whoever has the lock first. Then the old code is either used, and the request makes a new attempt, or worth nothing, and the check counts as wrong |
| two applications finish for the same new address | `ON CONFLICT DO NOTHING` waits for the first, and `SELECT` finds its account. Two sessions of one account |
| the answer with the token is lost | the code is used, the application gets `Void` and asks for a new code. The lost session is a hash whose token nobody has |

## 14. Signing in with Google

```text
app      POST /v1/sign-in/google { port, tag, verifier }      -> url
browser  Google                                               -> GET /v1/google/callback?state&code
server   exchanges the code, checks, makes a one-time code    -> 302 http://127.0.0.1:{port}/google/{tag}?code=
app      POST /v1/sign-in/google/finish { code, verifier }    -> session
```

The state `S` is a random secret. The nonce is `K("nonce", S)` and the PKCE verifier `K("pkce", S)`, both as hex, so the table holds neither. The challenge is S256.

| Request | Checks in order | Does | Answer |
| --- | --- | --- | --- |
| `POST /v1/sign-in/google` | 426; 404 if Google is not offered; 400 for a port below 1024; the limits, 429 | inserts the attempt | `GoogleStarted`: the endpoint of Google with `response_type=code`, `scope=openid email profile`, `prompt=select_account`, state, nonce, challenge, and `INUPM_PUBLIC_URL/v1/google/callback` |
| `GET /v1/google/callback` | no headers of ours, because a browser asks. The state: `UPDATE ... SET answered_at = now() WHERE state_hash = $1 AND answered_at IS NULL AND expires_at > now() RETURNING port, tag` | below | no row: 400 with a small page that says to go back to the application. Otherwise 302 to the application |
| `POST /v1/sign-in/google/finish` | 426; 400 | `UPDATE ... SET finished_at = now() WHERE code_hash = $1 AND verifier_hash = $2 AND finished_at IS NULL AND answered_at > now() - interval '60 seconds' RETURNING account_id`, inserts the session in the same transaction | `GoogleOutcome`, status 200. No row: `Failed` |

**The callback**, after its state counted:
1. `error=access_denied`: `problem=cancelled`. Any other error or no code: `problem=failed`.
2. Exchange the code at Google: 10 s, no redirects, at most 64 KiB, with the PKCE verifier and the client secret. No connection to the database is held meanwhile.
3. Read the ID token. Its signature is not checked: it comes from the token endpoint itself over TLS, which OpenID Connect Core 3.1.3.7 allows for exactly this case. A token that came any other way must never be read with this function.
4. `iss` is `https://accounts.google.com` or `accounts.google.com`, `aud` is our client and the only one, `exp` is in the future, `nonce` is ours, `sub` is 1 to 255 characters. Otherwise `failed`. **Google vouches** for an address only if `email_verified` is true and Google runs the mailbox: it ends in `@gmail.com` or `@googlemail.com`, or the token has `hd`. For any other mailbox `email_verified` only says that this person had it once, and somebody else may have it now.
5. The account, in one transaction:

| `sub` | Address | Result |
| --- | --- | --- |
| known | whatever it is now | that account. Its address stays |
| new | Google does not vouch for it, or it is no address for `clean_email` | `failed`. They can prove it with a code |
| new | of an account without a `sub` | that account gets the `sub` |
| new | of an account with **another** `sub` | `failed`. The address may have passed to someone else, who can prove it with a code. A `sub` is never replaced |
| new | unknown | a new account |

   `accounts.name` is filled in only if it is empty. If a unique rule stops the transaction, run it again, at most three times: somebody else made the row, and now it is found.
6. Store the account and the hash of a one-time code. `302` with `code=`.

Every answer of the callback has `Cache-Control: no-store` and `Referrer-Policy: no-referrer`. The query of this path is never logged. The address of the redirect is put together from the number and the tag of the row, which are typed and checked, so nobody can make this server send a browser anywhere else.

Limits a day: 60 from one IP, 600 from one network of IPv6, 5,000 in all. `GOOGLE_AUTH_URL` and `GOOGLE_TOKEN_URL` replace the endpoints only in debug builds.

| Attack or race | Why it is right |
| --- | --- |
| the callback comes twice | `answered_at IS NULL` in one `UPDATE`. The second one gets the page |
| finishing twice at once | the same with `finished_at`. One session |
| someone reads the one-time code out of the browser | without the verifier, which only went from the application to the server, the row is not found, and not used up either |
| someone sends the address of their own attempt to a victim | the one-time code goes to the computer of the victim, never to the one who has the verifier |
| someone brings their own one-time code to a waiting application | it belongs to another verifier: `Failed` |
| the application gives up before the browser comes back | nobody listens. The one-time code ends after 60 s |

## 15. Sessions

- One random token for each device. It ends **180 days after signing in**, whatever happens, because making it longer with every use would record when someone was last active. The person then signs in again and finds everything as it was.
- `auth::session` is `token_hash = $1 AND revoked_at IS NULL AND expires_at > now()`, and the extractors keep the ID of the session beside the account, so a connection knows which session opened it.

| Request | Who | Does | Answer |
| --- | --- | --- | --- |
| `GET /v1/session` | the session | | `SessionInfo`. An invitation is in it if it waits, is not past its time, the account is no member of that workspace, active or not, and the channel of a guest is not archived |
| `POST /v1/sign-out` | the session | `revoked_at = now()`, commit, then read the workspaces of the account and wake their senders. If they cannot be read, wake all | `Done`. 401 if it had ended: for the application that is the same |

| Race | Why it is right |
| --- | --- |
| signing out while a connection is made | a new connection wakes the sender when it arrives, and signing out wakes it after its commit. If the pass of the arrival did not see the end of the session, the commit came later, and so does its wake. Each pass looks at every connection before it delivers |
| deactivating while a connection is made | the same: a deactivation has a `seq` and wakes the sender after its commit |
| the server stops between commit and wake | all connections end with it |
| the commit of a sign-out is unknown | wake anyway and answer 503. The application asks again and gets 200 or 401 |

An hourly job, next to `forget.rs`, deletes attempts a day after their end, counts of days before yesterday, sessions 30 days after their end, and invitations 90 days after they ended or their time was over.

## 16. Workspaces and people

| Request | Checks in order | Does | Answer |
| --- | --- | --- | --- |
| `POST /v1/workspaces` | 426, 401, 400 for a text that is blank, too long, or not clean; the key is known: answer with that membership; 10 a day for each account, 429 | all in one transaction, see below | `Membership` |

**A new workspace**: the workspace with `founder_id` and `founding_key`, its counter, the founder as owner, the project with the prefix of `inupm_domain::prefix_of` and the five stages (section 11), the channel open to all with the founder as its member and manager and not linked to the project, `accounts.name`. `channel` must equal `inupm_domain::channel_name(channel)`. No events: nobody has a cursor below 1. The same key twice at once: the unique rule lets the second one wait, then `ON CONFLICT DO NOTHING` adds no row, and it answers with the workspace of the first.

Everything that happens to people **inside** a workspace is a command (section 3), so it runs under the lock, once, and reaches everyone live. `is_manager(R)` is owner or admin.

**`SetAccess`.** `to` unknown: `unsupported`.
- The member is active. R is a manager. If the member is an owner, or `to` is owner, R is an owner. Otherwise `unavailable`.
- `only_if` holds something else than the member has: nothing. The same access: nothing.
- The last active owner is not lowered: `unavailable`.
- Becoming a guest leaves them in their channels and takes the open places away. The `access` events say what they lost, and the delivery takes it off their computer.

**`DeactivateMember`.** Someone else: R may as in `SetAccess`. R: leaving, which everyone may. Never the last active owner. Not active already: nothing.
- They leave every channel as in `RemoveFromChannel` for oneself, with the lines `Manager` and `Left` by **them**, also in archived ones. In a private channel where no other active member is, they stay, because nobody else could ever open it. It is theirs again if they come back.
- Messages, tasks, and private projects stay. The place in `members` stays with `is_active = false`.
- The invitations that they sent still count. They came from the company.
- The link of the workspace ends, whoever made it, because they may know it and come back with another address. A manager turns on a new one. The same happens when `SetAccess` makes a manager less than one.

**`RestoreMember`.** R may as in `SetAccess`, with the access they had. Active already: nothing. They return to no channel. This is the only way back: links and invitations answer 404 to a deactivated person.

| Race | Why it is right |
| --- | --- |
| two owners lower each other, or both leave, at once | both take the counter first. The second one counts owners after the commit of the first, finds itself the last, and is refused. If anything ever goes around the lock, the trigger `keep_an_owner` takes it at the commit and looks again |
| R is lowered while a command of R waits | the access of R is read after the lock (step 2) |
| deactivated while they write | their batch comes before or after. After: 404 |
| deactivated at 5, brought back at 7, offline since 4 | `access` events for every scope at both. At B a scope is in `V` and gained, or lost |
| the undo of `SetAccess` comes after another manager changed it | `only_if` |

## 17. Invitations

Types in `protocol::workspaces`. "Manager" is `is_manager`, read again after the lock. Everyone else gets 404, as for a workspace that is not there.

| Request | Who | Checks after 426, 401, 404, 400 | Does |
| --- | --- | --- | --- |
| `GET .../invitations` | managers | | |
| `POST .../invitations` | managers | below | rows, commit, mails |
| `POST .../invitations/{id}/resend` | managers | sent 60 s ago, else 429 with `wait`; the limits | a new token, `sent_at`, 14 more days from now, commit, mail. The old token ends |
| `POST .../invitations/{id}/withdraw` | managers | | outcome `withdrawn` if it waits |
| `POST .../invitations/link` | managers | | `on`: makes one unless one counts. `off`: deletes it. `renew`: replaces it |
| `POST /v1/invitations/look` | any session | the token is a link, or an invitation for the address of this account; it counts; they are not deactivated there | |
| `POST /v1/invitations/join` | any session | the same, by ID only for their own address | below |
| `POST /v1/invitations/decline` | any session | | outcome `declined` if it waits for their address. `Done` also if there is nothing |

The first five answer with `Invitations` as it is afterwards (`POST` inside `Invited::Sent`), so an application that comes late or twice sees how it is. An ID that is not there changes nothing and says nothing about why.

**All that change something take the counter of the workspace first**, then read again whatever they decide on. Only `is_mailed` is set without it, for the row with the token of that mail. They make no `seq`, except a join: nobody but managers may know of them, so they are no events and no records, and addresses never reach a copy on a disk. Everyone hears of a join.

**Inviting.** 400: no address, more than `INVITED_AT_ONCE`, one that is not clean, access `owner` or unknown, a channel for someone who is no guest, a guest without one. Then under the lock, all or none:
1. The channel of a guest: not archived, and the inviter is in it. Otherwise `NoChannel`.
2. For each address in order: the address of a member, active or not: `Member`. An invitation that waits and is in time: `Waiting`. One that waits past its time ends as `replaced`.
3. The limits, 429. More than 500 that wait and are in time: 429 without `wait`.
4. Insert, commit, then mail one after the other, 25 s for all, in a task that goes on if the application hangs up. Each one that goes out sets `is_mailed`. One that does not still counts and shows up after signing in; the list says that no mail went out.

That an address has an account elsewhere is never told: nothing here looks for one.

Limits are counted as in section 13, after the counter of the workspace, in the order of this table, and addresses in alphabetical order, so two that invite at once never wait for each other in a circle.

| Limit a day (UTC) | Most | Above it |
| --- | --- | --- |
| mails of one workspace | 200 | 429 |
| mails of one person | 100 | 429 |
| invitation mails in all | 5,000 | 429 |
| invitation mails to one mailbox (section 13), from all workspaces | 5 | invited **without** a mail, as if it had failed. 429 would tell that others invited them |

**The mail** in the language of the inviter, which the row keeps for sending it again: who invited first, the workspace, to sign in to the application with this address, that it counts for 14 days, and `INUPM_PUBLIC_URL/i/<token>`. Names are cleaned first: every character that is no letter, digit, space, hyphen, or apostrophe becomes a space, then `clean_title`. So `evil.example` in a name is no link in the mail, and there are no line breaks. A name with nothing left becomes "inupm".

**The link.** Lets in as `member`. The token is `K("link", workspace, nonce)`. The table has the nonce and the hash of the token: managers are shown the link again, and a stolen backup opens nothing. If the token of a nonce does not fit its hash, `INUPM_SECRET` was changed: the old link still works until its end, and is shown as if there were none.

**`GET /i/<token>`** is one fixed page in both languages: copy this address, open inupm, paste it there. It **never looks at the token**, so it cannot tell a right one from a wrong one. `X-Robots-Tag: noindex`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`, `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'`. The path is logged as `/i/{token}`.

**Joining.** Find the invitation or link without a lock to learn the workspace; take the counter; read it again. Then:
1. It does not count any more, or is for another address, or the channel of a guest is archived: 404. An invitation that this very account accepted before goes on to 2, because the answer may have been lost.
2. They are a member already. Active: the invitation ends as `accepted`, nothing else changes, also not their access, and the answer is their membership. So a repeated request after a lost answer is right. Not active: 404.
3. Insert the member with the access of the invitation, or `member`, and `accounts.name`. The invitation ends as `accepted`. A waiting invitation for the same address ends too if they came through the link.
4. They enter one channel, with the line `Joined` by them: a guest the one of the invitation, everyone else the open channel that is not archived and has the lowest ID, if there is any. `place`, `seen`, and a missing manager as in `AddToChannel`; a guest never becomes a manager.
5. Events member, conversation, message, read_mark, one `seq`, commit, wake. No `access` event: they have no copy yet and begin with a snapshot.

| Race | Why it is right |
| --- | --- |
| accepting twice at once, or by link and address at once | the counter. The second one finds a member and answers with the same membership. `UNIQUE (account_id, workspace_id)` holds besides |
| accept and withdraw, accept and renew, accept and resend | the counter. Withdrawn first: 404. Accepted first: the manager gets a list without it |
| accept and deactivate the inviter, or lower them | an invitation does not depend on the inviter once it is sent. The link ends with them: joining later is 404 |
| two managers invite the same address at once | the second one finds `Waiting`. `one_waiting_invitation` holds besides |
| the manager is lowered while inviting | read after the lock: 404 |
| a guest is let in while the channel is archived | archiving takes the counter too (from the step on that has it) |
| the server dies between commit and mail | `is_mailed` is false, the list says so, and a manager sends it again |

## 18. What the application keeps, waits for, and removes

### Command or request

| Works without a network, through the queue | Needs a network, a request |
| --- | --- |
| everything of step 1, `RenameWorkspace`, `ChangeProfile` | signing in, a new workspace, joining, declining, all of invitations |
| `SetAccess`, `DeactivateMember`, `RestoreMember`, **shown as waiting** | signing out, which works at once and is told to the server later |

**Wishes.** `Workspace::wish(Command) -> bool` puts a command into a list that is not stored; `false` without a link. `Replica::notice` takes the list after its diff and appends it as one batch, only for the attached copy. So the crates `settings` and `app` ask without knowing the network, and the diff stays as it is. In a server workspace these domain functions wish instead of changing the value: `set_my_name`, `set_my_role`, `set_access`, `deactivate`, `restore_member`. `Replica::waiting_for(MemberId) -> Option<&Command>` lets a row in Members say "waiting for the server" and turns its menu off. A refusal is told with `RemoteEvent::Refused`, in words of its own for people. A role that changed offers an undo: `SetAccess` with `only_if`. Deactivating is asked first and offers no undo, because channels do not come back; "bring back" stands in the list of former members. Name and job are wished when the field is left or Enter is pressed, not for each letter.

**Requests about people** hold a waiting state in their view: the button is off and shows that it works, a second press does nothing, leaving the view drops the answer. After a failure the text stays, with a sentence of its own for: no connection, too many, not possible any more, the server failing. Nothing is tried again by itself, because the person is there. Members asks for `Invitations` when that side opens, when members change, and every 30 s while it is visible. Undo for withdrawing and for the link is not offered: another token would be needed.

**Hidden on a server workspace** through `Capability`: `Permission::needs` returns `Invitations` for `InvitePeople` and `Members` for `ManageMembers` and `ManageOwners`. The page Members needs `Members`, its invitations `Invitations`, name and job in the settings `Profile`, renaming (in the menu of the workspaces) `WorkspaceName`. The audit, the photo, the look, how to be reached, status, and presence still need `People`, which no server announces. Rows without an address show none.

### The seam between the simulation and the server

`crates/app/src/welcome/door.rs`, the only place that knows both. `SignIn`, `Choose`, `ProfileForm`, and `NewWorkspace` keep their steps and looks and never ask `Workspace` about signing in themselves.

```rust
pub enum Door { Simulated, Server(Entity<Remote>) }

/// `Now` keeps the simulation as immediate as it is, so its tests stay as they are.
pub enum Reply<T> { Now(T), Later(Task<T>) }

pub enum Sent { Simulated(SignInCode), Server { email: Arc<str>, attempt: Secret, sent: Instant } }
pub enum Who { Simulated(Verified), Server(AccountInfo) }
pub struct Inside { pub who: Who, pub found: Found }

impl Door {
    fn offers_google(&self, cx: &App) -> bool;                    // Ways, false until known
    fn send_code(&self, email: &str, last: Option<&Sent>, cx: &mut App)
        -> Reply<Result<Sent, SignInProblem>>;
    fn check_code(&self, sent: &mut Sent, code: &str, cx: &mut App)
        -> Reply<Result<Inside, SignInProblem>>;
    fn ask_google(&self, cx: &mut App) -> Reply<Result<Inside, GoogleProblem>>; // server only
    fn look(&self, token: Secret, cx: &mut App) -> Reply<Result<Invitation, EnterProblem>>;
    fn enter(&self, arrival: &Arrival, cx: &mut App) -> Reply<Result<Entered, EnterProblem>>;
}

pub enum Entered { Simulated, Server(WorkspaceId) }
pub enum EnterProblem { Offline, Failing, TooMany { wait: u32 }, Unavailable, SignedOut }
```

- `Simulated` calls the functions of the domain that `SignIn` calls today and returns `Now`. Its Google step stays the note of `sign_in/demo.rs`, which only renders for `Door::Simulated`, as do all demo notes.
- `SignInProblem` and `GoogleProblem` in the domain gain `TooMany { wait: u32 }`. The simulation never returns it.
- `Found` and `Invitation` of the domain stay the types of the views. The server door fills them from `SessionInfo`: `unread` 0, `is_open` false, the ID of an invitation as it is.
- `Arrival.who` becomes `Who`. `arrive(&mut Workspace)` stays for the simulation. With a server `SignIn` waits for `enter` first, and only then emits `Done`; the shell opens the workspace through `Remote`. Declines are sent after `enter` succeeded, as today, and an error of theirs is not told: the invitation shows up again.
- `NewWorkspace` makes its `key` when it opens and keeps it for every try. Its addresses go into one `POST .../invitations` after the workspace is there. If that fails the person is in, and is told that nobody was invited.
- Pasting a link is a further entry in `Choose` and in the menu of the workspaces, only with a server. `workspaces::read_invitation` finds the token; text before `/i/` that is not the address of our server is told as a link of another server, and nothing is asked.

**Waiting.** `SignIn` has one `waiting: Option<Waiting>` with the step it began in and its `Task`. While it is there every button that asks is off and no Enter does anything. Going back, another address, cancelling, and closing drop it, and dropping the task drops the answer. If a late answer was a `SignedIn`, its token goes to the list of sessions to end (below). That is why the answer is read by `Remote`, which outlives the view, and handed on only if the view still waits.

| New file in `crates/app/src/remote/` | Holds |
| --- | --- |
| `ask.rs` | one request of sections 13 to 17: a thread of its own, at most 4 at a time, 5 s to connect, 30 s in all, no redirects, at most 1 MiB. `Failure` as in `network.rs`, with `TooMany(u32)` |
| `loopback.rs` | the port for the browser |
| `keys.rs` | the token: `keyring`, or a 0600 file `keys.json` in the folder of `INUPM_DATA` in debug builds unless `INUPM_KEYCHAIN=1`. Always on a background thread |
| `account.rs` | `account.json`, 0600: server, address, name, memberships, which one was open last, `is_leaving`. Never a token |

`Address` loses its token: `Address::from_env()` is where the server is, and the session comes from `keys.rs` or `INUPM_TOKEN`. Tests use the file and a fake opener, never the Keychain or a browser.

**The loopback.** Binds `127.0.0.1:0`, before the request, and hands on the first `GET` whose path is exactly `google_return(tag)` and whose query is one `code` or `problem`. Everything else gets 404 and does not count, so another page cannot use up the answer. 5 s and 8 KiB for each connection, read side by side, at most 16 at once, so a silent one holds up nobody. It ends with the answer, after `GOOGLE_SECONDS`, or when it is dropped. Its answer is a small page that says to go back to inupm, `no-store`. The address goes to `cx.open_url` only if it is `https`, or `http` on a loopback address in a debug build.

### Several workspaces

- There is one `Remote` for the account with one `Replica` for each workspace that was opened. The open one has the connection. **The queues of all are sent**, one batch at a time, those of the open one first. An answer to one that is not open is kept in its queue as `accepted(seq)`, and its delivery comes when it is opened. So a change that waits is not held back by switching.
- Switching saves the copy, cuts the connection, shows the other copy from the disk, and connects with its cursor. Without a copy it loads a snapshot, and without a network it says so and stays.
- `GET /v1/session` at every start and before the list of workspaces is shown replaces the list in `account.json`. A workspace that is no longer in it is shown as closed to them; its copy stays until they sign out, because it may hold what was not sent.

### At the start

| Kept | Then |
| --- | --- |
| no account | sign in |
| an account, a copy of the last workspace | show it at once, then read the token and connect |
| an account, no copy | the list of workspaces, from the server |
| `is_leaving` | finish signing out first, then sign in |
| the token cannot be read | show the copy, say that the Keychain did not open, and offer to sign in again |
| 401 | the copy stays, "your session has ended", sign in again. The same address goes on with everything. Another address: as signing out, with its question |

The token is stored as soon as it is there, before a workspace is chosen, so someone who closes the window then is asked for the workspace only. If it cannot be stored they can work, and are told that they will have to sign in again next time.

### Signing out

1. Count the batches that wait and the texts in `unsent`, over **all** copies of the account. If there are any, ask, with the number of changes and the names of the workspaces, "Stay" as the default. Nothing is removed without that answer.
2. `is_leaving` in `account.json`, with `fsync`. From here on a crash ends in signing out.
3. In one write of `keys.rs` the token moves from the account to `ended`, the sessions that the server must still hear of. If that fails, the token is still used once in step 5, and the person is told.
4. Cut the connection, drop all replicas, delete every copy of this server in `sync/`, also those moved aside, take its workspaces out of the workspace file and save, forget the places in the window, and delete `account.json` last.
5. Show signing in. In the background `POST /v1/sign-out` with each token in `ended`: 200 or 401 removes it. Otherwise again at the next start and with every pause as in section 2.

| Case | Why it is right |
| --- | --- |
| signing out offline | the copies are gone at once, the session ends as soon as there is a network. Until then the token is only in the Keychain |
| the application dies between 2 and 4 | the next start sees `is_leaving` and does 3 to 5 again. Each of them can run twice |
| a batch is with the server while signing out | it counted as waiting in step 1 |
| another account signs in on the same computer | only one account has copies at a time, and step 4 removed all of them before |
| signing out while an answer of `Door` is on its way | its view is gone, and a token in it goes to `ended` |

## 19. Configuration of step 2

| Variable | Rule |
| --- | --- |
| `INUPM_SECRET` | Needed. Exactly 64 hex digits with at least 16 different bytes among the 32, as from `openssl rand -hex 32`. Otherwise the server does not start, and never says the value. A new one ends open attempts and the counts of the day. Sessions and invitations stay |
| `INUPM_PUBLIC_URL` | Needed. The origin only: `https`, or `http` on a loopback address |
| `INUPM_SMTP_URL` | Needed. `smtps://`, `smtp://...?tls=required`, or `smtp://` without TLS only for a loopback address |
| `INUPM_MAIL_FROM` | Needed. One address, with or without a name |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | Both or neither. One alone: the server does not start |
| `INUPM_BEHIND_PROXY` | `true`: the caller is the **last** address in `X-Forwarded-For`, which the proxy itself added, or the proxy if there is no plain address. `false` or nothing: that header is ignored and the caller is whoever opened the connection. Anything else: the server does not start |

`dev-seed` needs only `DATABASE_URL`. The server announces `Capability::STEP_2` once all of sections 13 to 17 are there.
