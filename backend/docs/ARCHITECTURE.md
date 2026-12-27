# How a shared workspace works

The contract between `backend/` and `client-desktop/`. The types are in `client-desktop/crates/protocol`, the tables in `migrations/`. If the code and this document disagree, one of them has a bug: fix it in the same change.

"Must" is tested. Sections 2 to 5 bind the server, 6 to 10 the application, 1 and 11 both. Sections 13 to 17 are about people and how they get in, and 18 about what the application does with that. Sections 20 to 28 are the whole chat of step 3: parts of a history, conversations that two people make at once, unread counts, frames without a number, files, pictures, looking for things, limits, configuration. Section 29 maps all of it to the domain of the application, and 30 says who builds what. Sections 31 to 45 are the whole tasks of step 4, with 46 and 47 as 29 and 30.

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
| workspace | always. Holds the workspace, all members, also those who left, and all tags that are not private |
| conversation | R is in it, or it is not private and R is no guest. Direct conversations and groups are always private |
| project with a keeper | R is the keeper |
| project without a keeper | R is no guest, or R is in any conversation linked to it |

A project holds its stages and fields, its templates, its tasks, and the comments on them; a private one also the tags that only its keeper has. Comments are never sent with their scope (section 43).

No role gives access to a private channel or a private project, not even owner. `may_see_open = access is not guest`, as `Permission::SeeOpenPlaces` in the domain.

### IDs

`protocol::ids` has the limits and the mint. Three rules besides:

- The application makes the ID of a message, a task, a conversation, a file, an emoji, a project, a status, a field and its options, a tag, a step, a comment, and a template before it sends anything. It saves the state of its mint in the same file as the queue (section 6). In a server workspace the counters `next_message` and `next_task` are not used, and the check of `next_task` in `saving.rs` goes away. Things without a server keep their local counters.
- The database key is always `(workspace_id, id)`. An ID that is used in another workspace is free here.
- The server uses its own `IdMint` for lines in a conversation, for private projects, and for the next task of a series with its steps. On a collision (`INSERT ... ON CONFLICT DO NOTHING` adds no row) it takes the next one.

Two devices that make an ID in the same millisecond collide once in 16,384 times. The later one is refused as `unavailable`, and its text is kept (section 8). Nothing is ever overwritten.

A reply that also stands in the conversation has a second ID, its **echo**. It is only the name of its second place on a screen: a view needs one ID for each row. It must be free among all `id` and `echo_id` of the workspace, and no command and no request ever takes it. Whoever has one says `id` instead.

## 2. Requests

All bodies are JSON. Paths and types are in `protocol::http`.

| Request | Answer |
| --- | --- |
| `GET /healthz` | 204, without a session |
| `GET /v1/session` | `SessionInfo`: active memberships only, the account, and the invitations that wait for its address |
| `GET /v1/workspaces/{id}/snapshot` | `Snapshot` |
| `POST /v1/workspaces/{id}/commands` with `Batch` | `Answer`, status 200 also for a refusal |
| `GET /v1/workspaces/{id}/live` | WebSocket, section 4 |
| `POST`, `GET`, `PUT`, `DELETE` under `/v1/workspaces/{id}/files` | files, section 24. Paths in `protocol::files` |
| `POST /v1/workspaces/{id}/search/messages`, `.../search/files` | section 26. Paths in `protocol::search` |
| `.../search/comments`, `.../search/comment-files` | section 44 |
| signing in and out | sections 13 to 15 |
| making a workspace, invitations | sections 16 and 17 |

| Status | `ErrorCode` | When | The application |
| --- | --- | --- | --- |
| 400, 413 | `malformed` | not readable, an ID out of range, no command or more than `BATCH_COMMANDS`, more than `BATCH_BYTES` | treats the batch as refused with `invalid`; it must not block the queue |
| 401 | `signed_out` | no session, a revoked one, one past its time | stops, keeps everything, says so |
| 404 | `unavailable` | no such workspace, no member of it, no longer active: the same for all. Also an invitation that is not there or not for this person, and a request that only managers may make | stops, keeps everything, says so. For a request about people: says that it is not possible any more |
| 409 | `changed` | a part of a file that is there with other bytes, or a file ID with another name or size | begins the upload anew, section 24 |
| 426 | `outdated` | `inupm-protocol` is missing or below what the server supports (now 2) | stops, keeps everything, says so |
| 429 | `too_many`, with `wait` in seconds, or without it if time does not help | a limit of sections 13 to 17 or 27. Which one is not told | for commands and parts of a file: tries by itself after `wait`, the queue stays as it is. For everything else: says when to try again, and never tries by itself |
| 507 | `over_quota`, `no_room` | the workspace has no room for more files, or the disk of the server has not | says which, keeps the message and its files unsent, tries again only when asked |
| 500, 503 | `failed` | anything else | tries again. For a request of sections 13 to 17: says so, and the person tries again |

**Protocol 2** begins with step 3. An application of step 2 would show a reply as a message and take the last 50 messages for all of them, so it is told to be outdated and keeps its queue. `RECORDS` is 2 as well: the new application loads its copy again, and keeps the queue, the texts, and the mint (section 6). Step 4 stays at protocol 2, because an application of step 3 can skip what is new (section 46). Its `RECORDS` is 3.

Checked in the order 426, 401, 404, 400, 429, 409, 507. A path that does not exist is 404 as well, and a method that a path does not have is 405 with `malformed`.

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
   Nobody else in the workspace can do anything meanwhile, so a batch that is not done 10 s after step 1 ends like a refusal: `full`, for the command that was running or next. It is looked at before each command, and before each task that goes on or back in its series. What the application sends takes milliseconds.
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
- `thread_mark` and `saved`: `record_id` is the message, `member_id` the owner. Only the owner ever hears of it.
- `pin` names the message, `emoji` the emoji. The scope of an emoji is the workspace.
- Deleting a message also notes `pin` if it is pinned and `saved` for each person who saved it, all with `after` none, and restoring it notes them with `before` none. The rows stay.
- `tag`, `comment`, and `template` name what they say. A tag is in the workspace, or in the private project of its keeper; one that becomes shared moves from there to the workspace.
- A comment that is added, deleted, or restored notes its task as changed, because the count in it did. Moving or deleting a task notes none of its comments (section 36).
- What a task says about others changes with them: section 38 lists what a move notes, 37 what a relation does.
- A reply that is sent, deleted, or restored notes its root as changed, because `replies` in it did.
- `access`: `member_id` may see the scope in `after` differently than before. For every member whom a command can affect, compute `V` before the first such change of the batch and after its last command, and note one `access` event per scope that differs. Those are the members that `AddToChannel`, `RemoveFromChannel`, `CreateChannel`, and `StartChat` name; every active member for `ChangeChannel` with `Privacy` or `Project`, with this channel and the projects before and after; with the scopes of the command; and the one that `SetAccess`, `DeactivateMember` and `RestoreMember` name, with every scope of the workspace, `Scope::Workspace` included. Someone who is not active sees nothing. A guest who enters a linked channel also gains its project.

### Commands

`unavailable` is the one answer for missing, deleted, taken, and forbidden. Write each check as one query or one function that returns only yes or no, so the difference cannot leak. `invalid` depends on the command alone and never on the data. A value or command that reads as `Unknown` is `unsupported`. Check `unsupported` and `invalid` first, then `unavailable`.

- **write in C**: R is in C and C is not archived. **post in C**: write, and everyone may post or R is a manager.
- **work in P**: P is in `V(R)` and not archived.
- Texts are cleaned with `limits::clean_title` or `clean_text`, then checked with `limits::fits`, and compared and stored clean.
- "Nothing" means accepted without an event.

| Command | Needs | Does | Events |
| --- | --- | --- | --- |
| `SendMessage` | see below. A text alone: post in C, the ID is free, body not blank | `position` = `last_position` + 1, author = R, `sent_at` = now | message |
| `EditMessage` | write in its C, R is the author, it is a text, not deleted, body not blank unless the message has files or a quote | body, `is_edited`. The same body: nothing | message |
| `DeleteMessage` | write in its C, R is the author, it is a text | `deleted_at`. With living replies its place stays (section 22). Deleted already: nothing | message, its root, pin, saved |
| `RestoreMessage` | as delete, and deleted at most 30 days ago and not emptied | clears `deleted_at`, keeps the position. Not deleted: nothing | message, its root, pin, saved |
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
| `RemoveFile` | write in its C, R is the author, not deleted, the file is one of its own, and words, a quote, or another file stay | `removed_at`, `file_names`. Removed already: nothing | message |
| `RestoreFile` | the same, removed at most 30 days ago | clears `removed_at`. There already: nothing | message |
| `MarkUnread` | R is in C, also if archived. `from` from 1 to `last_position`, a higher one counts as that | `seen` = `from` - 1, also back. The same: nothing | read_mark |
| `MarkThreadRead` | R is in the C of the thread, also if archived, and it is a root | the higher one, as `MarkRead`. No row, or not higher: nothing | thread_mark |
| `FollowThread` | R is in the C of the thread, also if archived. It is a root, and not deleted unless it has living replies | `choice`. A new row has `seen` = `last_position`. The same: nothing | thread_mark |
| `React` | write in its C, a message that is there and no line; an emoji of the workspace is not deleted, unless it is taken back; at most `REACTIONS` different ones, else `full` | the row. There, or not there, already: nothing | message |
| `PinMessage` | write in its C, a message that is there and no line, at most `PINS`, else `full` | the row, by R, at now. Pinned: nothing | pin |
| `UnpinMessage` | write in its C | deletes the row. None: nothing | pin |
| `SaveMessage` | R sees its C, a message that is there and no line, at most `SAVED`, else `full` | the row. Saved: nothing | saved |
| `UnsaveMessage` | nothing. A message that R did not save, or that is not there: nothing happens | deletes the row | saved |
| `CreateChannel` | see below | | conversation, message, read_mark, access |
| `ChangeChannel` | see below | | conversation, message, access |
| `SetManager` | manage C, the member is active and in C. Taking it from the last active manager: `unavailable` | `is_manager`, and the line `Manager`. The same: nothing | conversation, message |
| `StartChat` | section 21 | | conversation, read_mark, access |
| `AddEmoji` | `may(ManageEmoji)`, a good name that no other emoji has, else `taken`, a ready file of R for an emoji that none uses, at most `EMOJI` not deleted, else `full` | the row | emoji |
| `DeleteEmoji` | `may(ManageEmoji)` | `deleted_at`. The name is free. Deleted: nothing | emoji |
| `RestoreEmoji` | the same, deleted at most 30 days ago, the name is still free, else `taken` | clears it. Not deleted: nothing | emoji |
| projects | section 31 | | project |
| statuses, fields | sections 32 and 33 | | project, task |
| tags | section 34 | | tag, task |
| helpers, steps, comments, files of tasks | section 36 | | task, comment |
| `Relate`, `ChangeTask` with `Whole` | section 37 | | task |
| `MoveTask` | section 38 | | task, message, tag |
| `ChangeTask` with `Repeat`, and finishing a task that has one | section 39 | | task |
| `CreateTasks`, templates | section 41 | | task, template |
| `LinkMessage`, `SendMessage` with `shares` | section 42 | | message |

- **manage C**: C is a channel, R is in it and a manager of it, and it is not archived. No role replaces that, also not owner.
- `taken` and `full` come last, after every other check, and only where the table says so. The first could tell about something hidden; section 21 says why it does not.
- **stage fits**: it is a stage of the same project, and not deleted.
- **owner fits**: an active member, and the keeper if the project is private.
- `RestoreTask`: the task has a living stage, because deleting one moves deleted tasks too (section 32). Section 37 says what happens to its relations, 39 to its series. In a private project it always still fits.
- **after fits**: a task that exists in a project in `V(R)`, also if deleted or archived. The task itself is `invalid`.
- `only_if` for another field than `to` is `invalid`. It compares after cleaning, and before looking whether the new value fits: an undo that comes too late does nothing, whatever it would have set.
- The rights of R are those after the commands before in the same batch. After R left with `DeactivateMember`, every further command is `unavailable`, so the batch is refused.
- `last_number` and `last_position` never go down, so nothing is numbered twice.

**Rank.** `Rank::between(rank of after, next higher rank)`. Without `after`: `between(None, lowest rank)`. The neighbours are all tasks of the workspace, also deleted ones and those R cannot see; R only learns a number. If there is no room, one statement sets every rank to its place times `Rank::GAP`, with an event for each task that is not deleted, and the calculation runs again. "In that place already" means the next higher rank after `after` is the task itself, or it has the lowest one.

**`SendMessage`** with everything. `invalid`: more than `FILES` files or one twice, an `echo` without a `thread`, `echo` equal to `id`, a text with nothing in it although nothing comes along. Then, in this order, each one `unavailable`:
1. Write in C. Without a `thread`, or with an `echo`, also post in C: a thread may be answered by everyone in the channel, the channel itself only by whom it lets.
2. `id` and `echo` are free among all `id` and `echo_id` of the workspace.
3. `thread` is a message in C, no reply, no line, and there, or deleted with living replies.
4. Each file belongs to this workspace, was uploaded by R for a message, is ready, and is in no message yet, also not in a deleted one.
5. `forwards` is a message in `V(R)`, no line, not deleted. Its author, time, text, and files that are not removed are copied. If it has a quote itself, that quote is copied instead, with its source, because the words with it were meant for others. If nothing would be left: `unavailable`.

Then one row with one position, whether it is echoed or not, the files with their places, and the names of all files in `file_names`. Section 22 says who follows a thread from then on. Events: the message, the root.

**`CreateChannel`.** `invalid`: a name that is not exactly `inupm_domain::channel_name(name)`, is empty, or longer than `CHANNEL_NAME`; a purpose longer than `CHANNEL_DESCRIPTION`; more than `ADDED_MEMBERS`. `unavailable`: R may not `CreateChannels`, the ID is not free, one of the members is not active. `taken`: section 21. R becomes the first member and its manager, the others follow in the order of the command. The first line is `Joined` by R, and one `Added` with the others if there are any. `seen` of all is the position of the last line.

**`ChangeChannel`.** Manage C; `Archived` also in an archived one. `only_if` as in `ChangeTask`: another field is `invalid`, another value than the one there means nothing happens. The same value: nothing. Every change writes one line by R, and so does taking it back: what happened is not hidden.

| Field | Checks | Line |
| --- | --- | --- |
| `Name` | as in `CreateChannel` | `Renamed` |
| `Description` | at most `CHANNEL_DESCRIPTION`, cleaned with `clean_text` | `Described`, without the words |
| `Privacy` | becoming open: the name is free among open ones, else `taken` | `Privacy` |
| `Posting` | not unknown | `Posting` |
| `Project` | a project in `V(R)` without a keeper, not archived | `Project`. A reader who does not see the project is told that there is one, not which |
| `Archived` | | `Archived` |

**`AddToChannel`.** A direct conversation: `unavailable`, because its two never change; the application starts a group with all of them instead. A group: R is in it and no guest, `full` above `GROUP`, and the line is `Added`. Nobody can join one. A channel: no member or more than `ADDED_MEMBERS`: `invalid`. Someone who is no active member: `unavailable`. Double names count once.
- R is in C: C is not archived, R is no guest, and C is open or R is a manager. Whoever is in is passed over; if nobody is left: nothing. The line is `Added` with the new ones.
- R is not in C: only as `[R]`, which is joining. C is open, not archived, and R is no guest. The line is `Joined`. If C has no manager who is still active, R becomes one.
- Each new member gets `place` = `last_place` + 1, and `seen` at the position of the line, so old messages are not unread.

**`RemoveFromChannel`.**
- A direct conversation: `unavailable`. A group: anyone in it may take out anyone, and themselves, if two stay. No manager comes into it.
- Someone else: R is a manager, C is not archived, the member is in C. The line is `Removed`.
- R: in C, not archived, and not the last one in a private channel. Only active members count here: someone who left the company can neither lead a channel nor open it. If no other manager is left, the remaining member with the lowest `place` becomes one, with the line `Manager` before the line `Left`.

Also in a channel: thread marks and saved messages of whoever left stay in the tables. They are out of sight, and there again if the person comes back.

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
3. **Counts.** For each conversation with a `message` event in `E` in which R is a member: the `ReadMark` of R, also without a `read_mark` event. For each message with one, if R has a row for the thread below it: the `ThreadMark` of R, or its key in `removed` if the message is gone. Every reply gives its root an event. After R came into a conversation (a `read_mark` event of R without `before`): the `ThreadMark`s of R there, chosen as in section 5. So no event is written for a hundred people because one of them wrote. Section 22.
4. Send `Delivery { from: A, to: B, .. }`, **also if it is empty**.

`Conversation.project`, `ChatLine::Project.project`, `Quote.source`, `Message.task`, and each entry of `TaskDetails.former` and `TaskDetails.relations` are only filled in if what they name is in `V`. A `comment` whose task is not there is not there either.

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

It also answers what connections ask for (section 20), in the same pass and the same transaction, after the delivery of that connection. If the database cannot answer one of them, only the connection that asked ends, with `ComeBack`. And it is the only owner of who is there and who writes (section 23).

A pass: open one transaction as above, read B, group the connections with a cursor below B by cursor, read `E` and the records once per group, filter per reader, `try_send`, set the cursor to B. **A new connection is just one with an older cursor.** There is no second way to catch up, so there is no gap between catching up and living on.

- A full queue: forget the connection. It still passes on what is in the queue, which has no hole, then says `ComeBack`. Never wait for one reader.
- A pass also reads, for **all** connections and also without anything new, which members are active and which sessions still open something. No longer active: `Goodbye { Removed }`. Session over: `Goodbye { SignedOut }`. This comes before any delivery of the pass. So signing out only has to commit and then wake the senders of the workspaces of the account (section 15).
- A failed pass changes no cursor. Try again after a second.

### The connection

1. The application connects with the headers of every request. 401, 404, and 426 are answered before the upgrade, and so is 503 for a member who has 32 connections open.
2. It sends `Start` with the epoch and the cursor of its saved copy, within 10 seconds.
3. The server looks again whether the session counts and the reader is active, because time passed since the door. If not: `Goodbye { SignedOut }` or `Goodbye { Removed }` without a `Hello`. Otherwise it answers `Hello`. `resume` is `reload` if the epoch differs, the cursor is above `seq` or below `forgotten_seq`, or more than 5,000 events wait. After `reload` the server closes, and the application loads a snapshot and connects again.
4. After `continue` come the deliveries.

After `Start` the application may send `Load` and `Typing`. Anything else is skipped.

A `Start` with a protocol the server does not support: `Goodbye { Outdated }`. A connection also ends by itself at the `expires_at` of its session, with `SignedOut`. The server pings every 20 seconds. Both sides give up on a connection that was silent for 60. The server reads at most 64 KiB per frame, the application at least 64 MiB. In `tungstenite` that means raising `max_frame_size` too, which is 16 MiB without it. A server that shuts down says `ComeBack` to all.

## 5. Snapshot and epoch

**Snapshot.** The same kind of transaction: epoch, `seq`, `V(R)`, and all of each scope. It is a delivery in which everything was gained. The order of records means nothing.

What "all" of a conversation is, in a snapshot and in `gained`:

| Always | If R is in it and it is not archived | Otherwise |
| --- | --- | --- |
| the conversation; its pins; what R saved there; if R is in it, the `ReadMark` of R and the `ThreadMark`s of R there: the 50 with the newest replies, and those that are followed and unread, together at most 200 | the last `PAGE` messages of its timeline, with `from`; the root of each reply among them | no message. `from` = `last_position` + 1, so the application knows that it holds the end and nothing before it |

What "all" of a project is: the project with its living stages and fields, its living templates, and its living tasks with all their details. No comments and no history (section 43). All of the workspace has the shared tags too, also deleted and merged ones, because tasks keep their IDs.

Pins and saved messages are marks. Their messages come only if they are among the others; the application asks for them when it shows them.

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
| `SendMessage` with more | the same in its lane, with files, quote, and reply. The root gets one more reply. An echo is the same message in a second place |
| `RemoveFile`, `RestoreFile`, `React`, `ChangeChannel`, `SetManager`, `AddEmoji`, `DeleteEmoji`, `RestoreEmoji` | the field or the record. No line |
| `PinMessage`, `SaveMessage` and back | the mark |
| `MarkUnread`, `MarkThreadRead`, `FollowThread` | the mark, and the counts from section 22 |
| `CreateChannel`, `StartChat` | a conversation with these people. A chat that the view has already is left alone |
| `CreateProject`, `ChangeProject`, `AddStage` .. `RestoreOption`, `SaveTemplate` .. `RestoreTemplate` | the record. A new project has the five standard stages. Deleting a status gives its tasks the other one, restoring it gives them back as far as the queue did it |
| `CreateTag` | the tag, unless the view has a living one with that name: then its ID stands for that one, as with `StartChat`. `ChangeTag`, `MergeTag`, `DeleteTag`, `RestoreTag`: the field, the fate |
| `TagTask`, `SetHelper`, `AddStep` .. `RestoreStep`, `AddTaskFiles` .. `RestoreTaskFile`, `ChangeTask` with `Whole`, `Value`, `Repeat` | the one entry of the task |
| `Relate` | on both tasks. A circle that the view sees: nothing |
| `MoveTask` | project, a guessed or former number, and the stage by the rule of section 38, for the task and its parts. Only if it is in `from` |
| `CreateTasks` | as `CreateTask`, one after the other |
| finishing a task that repeats | only the stage. The next task comes from the server (section 39) |
| `AddComment`, `EditComment`, `DeleteComment`, `RestoreComment`, `ReactToComment` | the comment, and the count of its task. A new one stands at the end without a position |
| `LinkMessage`, `SendMessage` with `shares` | `Message.task`, with the key and title on the screen |
| `SetAccess`, `DeactivateMember`, `RestoreMember` | nothing. The row says that it waits (section 18), because nobody may believe that someone is out before the server says so |

Order of messages: by `position`, then those without one in the order of the queue, in the timeline and in every thread. Order of tasks: by `rank`, then the moves of the queue. A command whose record or `after` is not in the view does nothing, except that a new task then stands first. A message or a task that the base has already is not added again: the delivery can come before the answer.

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

One batch at a time: the first `waiting` one that can go (an entry whose files are not whole yet lets others pass, section 24), over HTTPS, with the same ID until there is an answer. The next one only after it. So only that one can ever have reached the server, and all others may still be changed or dropped here. Batches are never merged, so correcting a message that still waits is a second command, and the message counts as edited.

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

From step 3 on:

| In the application | In the view | Diff |
| --- | --- | --- |
| new message by me with files, a quote, or in `replies` | none | `SendMessage` with all of it, once its files are ready (section 24). A twin in the timeline (`said_in`) is the `echo` of its reply and never a command of its own |
| a file of my message is gone, or back | the other way | `RemoveFile`, `RestoreFile` |
| `Reaction.by` with or without me | the other way | `React`. Only for oneself |
| `Conversation.pins`, `Workspace.saved` | the marks | `PinMessage`, `UnpinMessage`, `SaveMessage`, `UnsaveMessage` |
| `ThreadMark.is_followed` | `choice` | `FollowThread` |
| `ThreadMark.seen` moved on | `seen` | `MarkThreadRead` with the position of that reply |
| `mark_unread_from` was used | `seen` | `MarkUnread` with the position of that message, at once. A bare `mark_unread` stays on this device |
| new conversation of the kind channel | none | `CreateChannel` |
| new direct conversation or group | none | `StartChat` |
| name, purpose, privacy, posting, project, archive | the field | one `ChangeChannel` each, with `only_if` if it takes an own change back |
| `Conversation.managers` | `managers` | one `SetManager` each, unless it follows from joining or leaving |

Order in a batch: conversations first, then what is in them, members and managers last.

From step 4 on, with the details of each line in section 46:

| In the application | In the view | Diff |
| --- | --- | --- |
| new project; its name, whether it is archived | none; the field | `CreateProject`; `ChangeProject` |
| new, changed, moved, deleted, or restored status, field, option | the other way | `AddStage` and the like. For a deleted status `into` is its `fate`. The order: `Place..` for the fewest that explain it |
| new tag | none | `CreateTag`, right before what needs it |
| name, colour, fate of a tag | the other way | `ChangeTag`, `MergeTag`, `DeleteTag`, `RestoreTag` with `from` = the fate in the view |
| `Task.tags`, `helpers` | the list | one `TagTask`, one `SetHelper` for each that came or went. Never the list |
| steps of a task | the list | `AddStep`, `ChangeStep` for each field, `PlaceStep`, `DeleteStep`, `RestoreStep` |
| `Task.parent`, `fields`, `repeat` | `whole`, `values`, `repeat` | `ChangeTask`, one for each |
| `Task.project` | `project` | `MoveTask` of the whole, or of a part that moved alone. No `ChangeTask` for the stage that the view gives it there |
| a bond | `relations` | `Relate` |
| several new tasks from one action | none | `CreateTasks` in a batch of its own |
| comments within the window | the comments | `AddComment`, `EditComment`, `DeleteComment`, `RestoreComment`, `ReactToComment` for oneself |
| files of a task | `files` | `AddTaskFiles` once they are whole, `RemoveTaskFile`, `RestoreTaskFile` |
| `Message.task` | `task` | `LinkMessage`, with `only_if` = what the view has |
| new message with `shared` | none | `SendMessage` with `shares` |
| new template, its name, `is_gone` | the record | `SaveTemplate`, `RenameTemplate`, `DeleteTemplate`, `RestoreTemplate` |

Order in a batch: projects, statuses, fields, tags (merges before names), then tasks from the top down with wholes before parts, moves, what is on tasks, relations, templates, messages, links, and last what is deleted: steps, tasks, then statuses, fields, and tags.

What is not here is not compared. A message outside of the parts that the application holds (section 20) is in neither the view nor the screen, so it can never look deleted.

**Not compared but asked for** (section 18, wishes): the name of the workspace, one's own name, job, look, photo, contact, availability, and status, access, deactivating and bringing back, adding an emoji.

**Read only, put back if changed:** the name of the workspace; members; the prefix of a project; the kind of a status and of a field; author, time, and lines of messages; author and time of comments. Projects, statuses, and everything else of step 4 too, as long as the server does not announce what sends it.

**Derived, never sent, never compared:** `number`, `key`, `former`, `subtasks`, `status`, `is_edited`, `delivery`, `history`, `follow_up`, `finished_at`, lines about the conversation (`Message.event`), key and title of `shared`, the inbox, the audit, all ledgers, all counters. Lines that the domain wrote for itself are removed by the write that follows the diff; the server sends the real ones.

**Of this device, left alone:** drafts, sections, stars, tabs, muting, kept-unread marks, recent searches, recent emoji.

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
| `Member.look` | from the record, or drawn from the ID without one or if it is not `is_known` |
| `Member.presence` | the `availability` of the record while the person is there (section 23), else `Offline`. For oneself always the availability |
| `Message.replies` | those of the thread that are held. Their number and authors come from `Message.replies` of the record |
| members with `is_active: false` | `former_members` |
| history of a task | what was loaded for it (section 43). Without `TaskHistory`: one entry `Created`, by and at from the record |
| `Task.comments` | those from `held` on, and pieces; the number from the record |
| `former` | `former`, with the prefix of each project. One whose project is not here is not in the record |
| `Tag.fate` | `Deleted`, `MergedInto`, or living |
| `Message.shared` | key and title of the task in the copy, else `was`. `shares_task` without `task`: a card without a name |
| `Unknown` values | as said at each enum in `protocol::records`. Compared after this step, so they are never sent back |

The clock of a server workspace is the real time in the zone of the workspace.

Only records that differ between the old and the new view are written, so everything else on screen keeps its place. In step 1 a server workspace runs none of these: sample colleagues, rules, scheduled messages, repeats, due reminders.

**Capabilities.** A server workspace hides every entrance to something whose `Capability` is not in the list, including menus, shortcuts, slash commands, and pages. The list of the last `Hello` or snapshot counts. Local and sample workspaces are not touched.

## 8. Refused

1. Remove the entry.
2. **Take along what depends on it:** every later batch that names a message, a task, a conversation, an emoji, a project, a status, a field, an option, a tag, a step, a comment, or a template which a removed batch created, and so on from there. A task that only stands `after` a refused one stays, with the `after` of that `CreateTask` instead. Those batches never left this computer, so they may change.
3. Everything else stays. Whether it still makes sense is for the server to say.
4. Compute the view and write it. The screen is back at the version of the server.
5. Texts of removed `SendMessage`, `EditMessage`, `CreateTask`, and `ChangeTask` (title, description) go into `unsent`, in the same save that removes the entry. From step 4 on also those of `CreateTasks`, `AddComment`, `EditComment`, `AddStep`, and `ChangeStep`, with the files of a comment.
   A `CreateTag` that is refused does not take a task along that only has the tag: the tag is left out of that batch, which has never left the device. The same for a value, an option, and a step that something stands `after`. A `CreateProject` takes along everything in the project, and is told once.
   So do the own files of a removed `SendMessage`: `unsent` keeps their paths, and pasted bytes are kept in the data folder until the person lets go. A removed `CreateChannel` or `StartChat` takes the messages in it along, and they are told together, once.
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

**Undo from step 3 on.**

| Undone | Command | If it came too late |
| --- | --- | --- |
| deleting a message | `RestoreMessage` | after 30 days `unavailable`. Its reactions, pin, files, and place in the thread are as they were. Without the pin, if the conversation has `PINS` others by now |
| taking out a file | `RestoreFile` | the same |
| a pin, a saved mark | the opposite. A pin comes back as the newest one | the message is gone: `unavailable` for a pin, silent for a saved mark |
| a setting of a channel | `ChangeChannel` with `only_if` = what was set | someone set something else: nothing happens |
| a manager, a member | the opposite, through `chat_log` as above | |
| creating a channel | archives it. Nothing deletes a channel | |
| an emoji | `RestoreEmoji`, `DeleteEmoji` | the name was given again: `taken` |
| a photo that was taken away | `ChangeProfile` with the same file | a file that nobody uses stays for a day, then `unavailable`, and the application uploads the picture again if it still has it |
| passing a message on | `DeleteMessage` of the new one | |

**Undo from step 4 on.** Every one of these is a command that names what it takes back, so an old undo finds a newer change and does nothing.

| Undone | Command | If it came too late |
| --- | --- | --- |
| a field of a task, with `Whole`, `Value`, `Repeat` | `ChangeTask` with `only_if` = what was set | someone set something else: nothing |
| a tag, a helper on a task | the opposite `TagTask`, `SetHelper`, a tag with `before` | already so: nothing |
| a step | `DeleteStep`, `RestoreStep`, `ChangeStep` with `only_if` | nothing, or after 30 days `unavailable` |
| the order of steps, fields, statuses | `Place..` of what was moved, behind its old neighbour | it goes behind that one, wherever that is by now |
| a relation | `Relate` with `only_if` | it would close a circle by now: `unavailable`, and the person is told |
| moving a task | `MoveTask` with `from` = where it was put, and `Whole` | it is somewhere else: nothing. Others have to do with it, and it was private: `unavailable` |
| finishing a task that repeats | `ChangeTask` of the stage with `only_if` | the next one stays if someone worked on it |
| deleting a status | `RestoreStage` | tasks that moved on stay where they are |
| deleting a field, an option, a template | `Restore..` | the name is taken: "name 2" |
| deleting or merging a tag | `RestoreTag` with `from` | merged elsewhere or restored since: nothing. The name is taken: merged into that one |
| making a tag | `DeleteTag`, only if it was new (it is not in `replaced_tags`) and no other task has it | |
| a name or colour in the setup of a project | the same command with `only_if` | nothing |
| making several tasks | `DeleteTask` for each | |
| making a project | `ChangeProject` to archived. Nothing deletes a project | it is the last open one: `unavailable` |
| linking a message | `LinkMessage` back, with `only_if` | nothing |
| a comment, a file | `DeleteComment`, `RestoreComment`, `RemoveTaskFile`, `RestoreTaskFile` | after 30 days `unavailable` |

The rule of `own` (section 6) holds for every value above that has an `only_if`: a delivery that brings another value takes the undo away. `can_change_task` and the checks of `undo_place`, `undo_stage`, and `undo_relation` stay on the screen, but the server asks again, so an undo in an archived project is refused.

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
| Rakit | Rani (owner), Dewi (member), Budi (member) | `umum`, open, all three, managed by Rani; `keuangan`, private, Rani and Dewi, managed by Rani | `Gudang` (`GD`), shared; `Pribadi` (`PR`) of Rani, of Dewi, and of Budi |
| Lain | Sari (owner) | `umum`, open, Sari | `Lain` (`LN`), shared; `Pribadi` (`PR`) of Sari |

Every project has the five standard stages with the IDs `project * 10 + kind` (0 not started, 1 in progress, 2 in review, 3 blocked, 4 done) in the order not started, in progress, in review, blocked, done. It prints one line per person: name, workspace ID, member ID, token, separated by one space.

The address of a person is their name in small letters at `{workspace ID}.test`, such as `rani@2147483648.test`. So signing in with a code works for them too, and the code is in the mailbox of `compose.yml`.

## 12. Known limits

- The last change to arrive wins, also in a long description, and also if it was written offline long before.
- One slow query of one workspace delays only that workspace. Batches of one workspace run one after the other.
- A snapshot and a gained scope come in one piece, with at most `PAGE_BYTES` of texts for each conversation that the reader is in. Someone in some hundred conversations full of very long messages has a slow start.
- A batch with more than 5,000 events, such as opening a project to a very large company, makes everyone load a snapshot instead of a delivery.
- The source of a quote is filled in when the message is read. If the reader gains that conversation later, a message that they hold stays without a source until it changes or is loaded again. If they lose it, the application takes the source out of every message it holds, because the server does not send those again.
- The names of tags that are not private are for everyone in the workspace, also for a guest who sees none of the tasks with them.
- A relation can be refused because of a circle through tasks that a guest does not see. They learn that there is one, not where.
- When a reader gains the project of a task, messages about it that they hold stay without the link until they change or are loaded again, as with the source of a quote. So do the old keys in that project, and the relations to its tasks, of the tasks that they saw before. If they lose it, the application takes both out of every task it holds, because the server does not send those again.
- Taking a task out of Pribadi shows its comments, files, and steps to others. Its history from that time stays hidden.
- Deleting a status with very many tasks, or moving a task that very many messages are about, is one event for each of them. Above 5,000 everyone loads a snapshot.
- A deleted message stays readable to the server for 30 days, so that it can come back, and in backups as long as those are kept.
- Several workspaces that are stuck at the same time can still use up the connections to the database, because each may take a third.
- The number of requests at once has no limit, nor has the number of snapshots that wait to be read by a slow network. The proxy in front must limit both, for each address. The server itself only ends a connection that takes nothing from it for 75 s: one that never asks, sends a request letter by letter, or does not read its answer. The first byte after an answer gets the 75 s anew, so a request (50 s at most) on an old connection is not cut. A proxy should keep unused connections to the server for less than that. While a part of a file comes in (section 24) this does not count, because that has its own limits.
- Whoever sends something with an ID learns whether that ID is free, also if it is used where they cannot look. They learn nothing else about it.
- The entries of a history have numbers, and pages need them. Whoever sees a gap, or a first entry with a high number, learns about how many entries there may have been that they do not see, for instance from the time in Pribadi. Joined entries leave gaps as well, so it is no exact count.
- The number of tasks has no limit, nor do all their texts together, nor all templates of a workspace. One member who wants to can send enough long descriptions in some minutes to make everyone's snapshot larger than the 256 MiB that the application takes. What a workspace may hold is still to be decided.
- Whoever deletes a status with about a thousand tasks that repeat into one for finished work, or restores one like that, can hear `full` (section 3): each one makes a whole new task.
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

`dev-seed` needs only `DATABASE_URL`. What the server announces is in `CAPABILITIES` in `src/sync/mod.rs`. Section 30 says when it announces more.

## 20. Parts of a history

Types in `protocol::windows`. From step 3 on the application holds only parts of what was said.

### Words

- A **lane** is one row of messages: the timeline of a conversation, `(C, none)`, or the replies in one thread, `(C, root)`. A reply with an echo is in both.
- **Living** in the timeline: not deleted, or deleted with living replies, which shows as `MessageContent::Deleted`. Living in a thread: not deleted.
- There is **one counter of positions for each conversation**, for messages, lines, and replies alike. So the positions in one lane have gaps, and a gap means nothing. Only a stretch says that nothing is missing.
- A **stretch** `[from, to]` of a lane says: every living message of that lane with a position in it is here. Without `to` it is `[from, end)`, whatever comes there later.

### What the application holds

For every lane that it knows:

- one **tail** `[floor, end)`. Every conversation in the base has one for its timeline. A thread has one once it was opened or came with a page. A thread whose root says that it has no replies has the tail `[1, end)` without asking.
- at most one **island** `[a, b]` with `b` + 1 < `floor`, for whoever went to an old message.

Everything else that the base holds is a **piece**, held apart, and it needs a reason:

| Reason | Until |
| --- | --- |
| it is the root of a reply that is held, or of a thread lane that is held | the last of those goes |
| it is pinned or saved, and was loaded for that | the mark goes, or the list of them was closed and more than 200 such pieces are held |
| the queue, a draft, or the open place names it (`Replica::hold`) | it is not named any more |

### Invariants

After every step, with `S` the workspace of the server at the cursor:

- **W1.** For each lane, the base holds exactly the living messages of `S` that are in its tail or island, each one as it is in `S` for this reader.
- **W2.** Each piece is as in `S`, and has a reason.
- **W3.** Tail and island of a lane do not touch or overlap. If they would, they are one tail.
- **W4.** The root of every held reply is held.
- **W5.** Nothing is held of a conversation that is not in `V(R)`.
- **W6.** A view shows one stretch, the tail or the island, and never two as if they were one. Pieces are shown only where a single message is shown: as the root of a thread, in the lists of pins and saved messages, in a quote.
- **W7.** The queue lies on top of the tail, never of an island. Whoever writes while they look at an island is taken to the tail.

From W1 follows what the user must be able to rely on: the base equals a fresh load of the same stretches at the same cursor. **That is the test**: random commands of several people, random loads, losses, reloads, and trims, and after each step compare every stretch and piece with the model.

### What the server does

It **does not know what a connection holds**. It sends every changed record that the reader may see (section 4), and the application decides. That costs a few bytes for messages that are dropped at once, and saves a state that could be wrong.

`Load` comes over the open connection. The connection hands it to the sender, at most `LOADS` (8) at a time for each connection. With the ninth it says `ComeBack`, because an application that keeps the rules never does that. The sender wakes, and answers in a pass: **after the delivery to that connection, in the same transaction**. So the page is read at B, and `Page.at` is B, which is the cursor of the connection by then. A pass answers at most 2 loads of one connection and 16 in all, those that waited longest first, and wakes itself again if some are left. The requests of a connection end with it.

`V(R)` at B decides. A conversation out of sight, one that is not there, a thread that is no root or is gone: a page without stretches, all the same.

`n` = `PAGE` (50). Rows are read in the order of the index `timeline` or `replies`, with one more than `n` to know whether there are more. A page ends early with the message that goes above `PAGE_BYTES` of texts.

| Load | Rows of the lane | Stretch |
| --- | --- | --- |
| `Latest` | the last `n` | `from` = position of the first of them, or 1 if there are no more before it. No `to` |
| `Earlier { before }` | the last `n` below `before` | `from` as above, `to` = `before` - 1 |
| `Later { after }` | the first `n` above `after` | `from` = `after` + 1, `to` = position of the last of them, or none if there are no more after it |
| `Around { message }` | the last 25 up to and with the position of the message, and the first 25 above it | `from` and `to` as above. If the message is not living in this lane, but in this conversation: around its position. Otherwise no stretch |
| `Messages` | those of at most `PIECES` (50) IDs that R may see and that are living | none |
| `Threads { before }` | see section 22 | one tail for each thread |

`before` below 1, `after` above `last_position`, more than `PIECES`: a page without stretches. Every page and every `ScopeContent` also has the root of each reply in it. A stretch of a thread comes with the root also if it has no reply, and with the `ThreadMark` of R if there is one.

### What the application does, step by step

**A snapshot, or a gained conversation.** Drop everything of that conversation: tail, island, pieces, thread lanes, marks. Take the records. The tail of the timeline is `[from, end)`, with `from` = 1 if it is missing. Records of messages before `from` are pieces. Views that show an island or a thread of it ask again, with `Around` for the message that stood on top, or `Latest`. The queue stays as it is and lies on top.

**A delivery**, only if `from` is the cursor:
1. `lost`: drop everything of the scope.
2. `gained`: as above.
3. `removed`: drop the message, wherever it is. The stretch stays as it is: that nothing is there is now the truth.
4. `records`: a conversation that has no tail yet and was not gained is a new one: its tail is `[1, end)`. A message replaces the one with its ID. If it is not there yet: keep it if it is in a stretch of one of its lanes, or if it is a piece with a reason. Otherwise forget it.
5. Drop pieces without a reason, and the `ThreadMark`s of conversations that R is not in: someone who leaves an open channel still sees it, and gets no event for each mark. Set the cursor.

**A page:**
1. No such request is open: ignore it.
2. `at` is not the cursor: a mistake of the server. Connect again.
3. For each stretch: the conversation is not in the base any more: ignore the stretch.
   - The lane has no tail yet, and `to` is missing: it is the tail.
   - It touches or overlaps the tail (`to` is missing, or `to` + 1 >= `floor`): `floor` = the lower one of both.
   - It touches or overlaps the island: the island becomes both together.
   - Neither, and it came for `Around`: it is the new island. The old one goes.
   - Neither, otherwise: the tail or island that it was asked for is gone or was trimmed. Ignore the stretch.
4. If tail and island touch now, they are one tail.
5. Take the records as in 4 and 5 of a delivery. The cursor stays.

**Scrolling up** asks for `Earlier { before: from }` of the stretch in view, once its top comes near, one at a time for each lane. **Down** in an island asks for `Later { after: b }`. With `from` = 1 there is nothing above, and the view shows the beginning of the conversation. Only then.

**Going to a message** (a search result, a pin, a saved message, the source of a quote, a link): it is held in a stretch: scroll there. Otherwise `Around`, with its lane, and show the island. The page comes without the message: say that it is not there any more. "To the newest" leaves the island and drops it.

**Trimming.** Raising `floor` keeps W1, so it is allowed at any time, but only for a lane that nobody looks at: a timeline with more than 500 messages goes back to its last 200, and of the closed threads the last 20 keep their lane. An island goes with the view that showed it. The view of the replica and the screen are written in the same step, so the diff (section 7) never takes a trimmed message for a deleted one.

**Saving.** The file has `from` and `to` of every tail. Islands and thread lanes are not saved.

**Offline.** What is loaded can be read. Where a page would be asked for, the view says that older messages need a connection, and asks by itself once there is one.

### Why

| Race | Why it is right |
| --- | --- |
| a message comes while a page is on its way | both go through one sender and one connection in order. The page is as at the cursor, so it has the message if the delivery before it had it, and has it not if the delivery comes after |
| a message is edited, deleted, or restored in a part that was asked for but is not there yet | the same: dropped from the delivery, but the page that follows was read later |
| a page over HTTPS beside the connection would come at any time | that is why loads go over the connection |
| the place is lost between asking and answering | the page is read with `V` at B: empty. A page that was sent before is dropped by `lost`, which comes after it |
| lost and gained while someone scrolled up | gained replaces the tail. The page that was asked for the old one was answered before, and dropped with it, or comes after and touches the new one or not. Step 3 decides from what is there, not from what was asked |
| the tail was trimmed while `Earlier` was on its way | the page ends before the new `floor`, does not touch it, and is ignored. No gap |
| an old message is restored, or a placeholder appears, above what is held | not in a stretch, so it is forgotten. It comes with the page for that part |
| the last reply to a deleted message goes | its root is `removed`, for the timeline and as a piece |
| an echoed reply far up in its thread | it is in the stretch of the timeline and held for that. The lane of the thread says nothing about it until it is loaded |
| reload in the same or another epoch | everything of the server is replaced, everything of the person is in the queue |
| 1,000 messages while someone was offline for a day | up to 5,000 events come as a delivery, which extends the tail without a gap. Above that a snapshot replaces it |

## 21. One conversation, made twice

**`StartChat`** means "get or make". `invalid`: nobody, R among them, one twice, or more than `GROUP` - 1. `unavailable`: one of them is not active. Guests may too. One other person makes it a direct conversation, more a group. Under the lock:

1. **Look.** Direct: the pair, through the unique index `one_direct_for_a_pair`. Group: one with exactly this set of people, R among them. Of several, the lowest ID.
2. **Found:** nothing happens, no event. The answer has `Replaced { from: id, to: found }` if the IDs differ. Every later command of the same batch that names `from` means `to`.
3. **Not found:** the ID must be free, otherwise `unavailable`. Insert it, private, without a name, without managers, with R at place 1 and the others in the order of the command, all with `seen` 0. No line. Events: conversation, read_mark and access for each person.

The answer is stored in `commands` with `replaced`, so a repeated batch gets the same one.

Nobody else sees a direct conversation or a group, also not the owner. Someone who is deactivated stays in both: the people of a direct conversation never change. Nobody can write in a direct conversation whose other person is not active; everything in it stays readable. A group with two people left stays a group.

### What the application does with `replaced`

In one step, before anything else of that answer, for each `from` → `to`:

1. In every entry of the queue, `from` becomes `to`, in every field that names a conversation. Only `StartChat.id` stays as it is, so the entry keeps meaning what it meant.
2. The conversation `from` leaves the view. What was queued in it lies on top of `to`.
3. Of this device: the draft (with a draft in both, the text of `from` goes below the other, and its files too), star, section, tab, open place, uploads that belong to messages in it, `unsent`.
4. `from` → `to` goes into `aliases` of the copy, the last 100. The workspace file is written after the copy and may still name `from` at the next start. Then 3 runs again.

**The same happens at once** when a delivery or a snapshot brings a direct conversation with the person, or a group with the set, of a `StartChat` that still waits. `StartChat` is sent all the same, and its answer then says nothing new.

| Race | Why it is right |
| --- | --- |
| Rani writes to Dewi and Dewi to Rani for the first time, at once | the lock. The second one finds the pair, both messages are in one conversation, and one of them is told which. The unique index holds besides |
| the same with a group | the lock, and step 1. No index can hold a set, so this rests on everything taking the counter |
| the answer is lost | asked again with the same command ID: the same `replaced` |
| the delivery of the other one's conversation comes before the answer | the application replaces already then. Commands that go out later name `to` |
| the batch in flight is changed by step 1 | it has its ID. If the server knows it, only the first answer counts. If not, it runs with `to`, which exists |
| the application dies between answer and save | the entry still waits, is sent again, and gets the same answer |
| the application dies between copy and workspace file | `aliases` |
| someone is added to the group that was found, at the same time | whoever has the lock first. Then the set is another one, and a new group is made |

**Names of channels.** A name must be free **among open channels**, archived ones included, and among the private channels that R is in. Otherwise `taken`.

- An open channel is seen by everyone except guests, so `taken` tells members nothing new.
- **That a hidden private channel has the name is never told.** A second one with the same name is made, and both exist. Whoever is in both sees the same name twice and can rename one.
- A private channel that becomes open must have a free name: `taken`, and the manager chooses another one first.
- What is left: a guest who manages a channel and renames it learns that some open channel has a name. That it exists is no secret of the company from its own members, and guests are asked in by name.

Two who choose one name at once: the lock, and the index `one_open_channel_with_a_name`. The second gets `taken`, its channel leaves the screen, and what was written in it is kept as in section 8.

## 22. Threads, marks, and counts

### Threads

A reply names its root in `thread`. The root is no reply: threads are one deep, held by the key `a_thread_begins_with_no_reply`. A reply never moves.

`Message.replies` of the root has the number of living replies, the position and time of the last one, and up to `REPLY_AUTHORS` (5) people who wrote last. The trigger `count_replies` keeps the first three, and the people are read with the page. The application shows these numbers, never the length of what it holds.

**A deleted message with living replies** keeps its place as `MessageContent::Deleted`: without text, files, quote, and reactions, with author, time, and `replies`. When its last reply goes, it is `removed`. When a reply is restored, it is there again.

**An echoed reply** is one message. Editing, reacting, deleting, pinning, and saving are about its `id` and show in both places. Its replies are those of its thread. It counts as unread in the timeline and in the thread, each with its own mark.

### Who follows a thread

A row in `thread_marks` exists for whoever has something to do with a thread. It is made with a **reply**, never by a message alone, and only for people in the conversation:

| Who | `is_involved`, and `seen` of a new row |
| --- | --- |
| the author of the reply | yes, position of the reply. If the row was there: `seen` = the higher one |
| the author of the root | yes, position of the reply - 1 |
| whom the root or this reply calls by name | the same |
| everyone, if the root or this reply calls `@kanal` | the same |
| whoever uses the bell | as before, `choice` set. A new row: `last_position` |

- `inupm_domain::called(text, names of active members)` finds who is called, up to the 100th `@` of a text, because everyone waits for the lock meanwhile, with the same code that the application uses. `EditMessage` of a reply, or of a root with replies, does the same for whoever is called newly; `seen` of a new row is then right before that reply, or before the last living one.
- **`@sini` makes nobody a follower.** It would store who was there at that moment.
- `choice` wins over `is_involved`. Nobody is taken out of a thread because a text was edited.
- Keywords of a person and teams are of the device, so they make nobody a follower here.

### Counts

`unread` counts texts by others that are living and above `seen`, up to `COUNTED` (1,000), which means "that many or more". No lines, no placeholders. `first` is the position of the first one.

- **`ReadMark`**: over the timeline, for conversations that R is in.
- **`ThreadMark`**: over the thread, for each row of R, whether followed or not. `last_at` is that of the last living reply.

The server derives both at B, whenever it sends a mark: in a scope, after an event of that mark, and after any `message` event in that conversation or thread (section 4, step 3). So a new message brings its reader the message and the right count in one delivery, also if older unread ones are not loaded. One statement counts for all connected readers of a pass.

**In the application** a count must also follow the queue. For a lane with `floor` <= `seen` + 1 everything that is unread is here: count it from the view, with a waiting `MarkRead`, `MarkUnread`, and `MarkThreadRead` applied. Otherwise take the count of the server. A waiting mark that is not covered by the tail: `MarkRead` to the end is 0, anything else stays at the count of the server until the answer is there.

`Conversation` in the domain needs both: `first_unread` is a message to draw the line above, which may not be loaded, and `unread: Option<{count, first position}>` is what lists show. `is_unread` asks the second one.

**Marks.** `MarkRead` and `MarkThreadRead` only go up, so an old device does no harm. `MarkUnread` may go down, and means "from here". Marking a whole conversation unread without a message stays on this device, as before. The position that is sent is that of the last message **that was shown**, not the end of the conversation: whoever reads an island marks nothing.

| Race | Why it is right |
| --- | --- |
| Rani reads on the laptop while Dewi writes | `MarkRead` names a position. What came after it stays unread |
| two devices, one far behind | the higher one wins |
| `MarkUnread` here, `MarkRead` there | the last one to arrive, as with every field |
| a reply is deleted that somebody did not see yet | a `message` event, so the counts are sent anew |
| someone leaves and comes back | `seen` of the conversation is set anew (section 3), rows of threads are still there |

### The page of threads

`Load::Threads { before }` returns the threads that R follows, with at least one living reply, in conversations that R is in and that are not archived, newest reply first: `THREADS` (15) roots after `before`, with the `ThreadMark` and the last `THREAD_REPLIES` (3) replies of each as its tail. `next` is where the next page begins.

The application holds `ThreadMark`s from three places: the scopes (section 5), deliveries, and this page. The page of threads shows those that it holds and follows, unread ones first, then by `last_at`. It is complete down to the last `next`; below that it asks for more when someone scrolls. A gained conversation or a reload sets that back to the beginning. A thread without its root or without its tail in the base is asked for with `Load::Messages` or `Latest`.

## 23. Who writes, and who is there

Two frames without a number. They are in no table, no event, no log, no copy, and no file. A lost one is no harm: the next one, or time, corrects it.

**Everything about them belongs to the sender of the workspace**, which has the list of connections. So nothing about it is shared, and it ends with the sender.

### Typing

1. The application sends `Typing { lane }` when a key changes the text of a message to a conversation where the person may write, at most every `TYPING_EVERY` (3) seconds, and not while nothing is connected. Never for an edit, and never for a text that is empty.
2. The connection drops what comes less than 2 seconds after the last one, before anyone else hears of it.
3. The rest goes to the sender through a queue of 256 with `try_send`. A full queue: dropped.
4. The sender keeps, for each conversation in which someone writes, who may read and who may write in it, loaded at the B of its last pass. **A pass with any event forgets all of that.** Before it passes a frame on it looks whether a pass is due, and if so runs that first. So after a change of rights that was delivered, nobody hears of it any more.
5. Someone may write in the lane: post for a timeline, write for a thread. It goes to every other connection whose reader is in the conversation, with `try_send`, if fewer than half of its 16 places are taken. Never to one that has a delivery waiting. Not to other devices of the same person.
6. The application shows it for `TYPING_COUNTS` (6) seconds, or until a message of that person arrives in the lane, or the person goes offline, or the connection ends. A frame that comes within a second of the last message of that person there is dropped: the two do not take the same way, so the message can overtake it.

Whoever only reads an open channel without being in it is told nothing. Nobody has to stop anything: silence is the end.

### Presence

- **Online**: at least one connection of that person has its `Hello`. **Offline**: none for 30 seconds. The grace is for a network that changes, and for a reload.
- The first frame after `Hello` is `Presence { is_whole: true, came }` with all who are there. After that only changes, gathered for one second, so a server that restarts does not say everything a hundred times.
- Every active member hears of every other one, guests too: they see all members in the workspace scope already. Someone who is deactivated is `left` at once.
- A `Presence` that does not fit into the queue of a connection: that connection gets `is_whole` with its next one.
- **Away is a choice, not a clock.** The application has no timer that watches whether somebody is there, and the PRD (6.11) forbids one. What a person chooses is `Availability` in their record, and it is a change with an event like the job. What others see: not online: offline. Online: the availability.
- A person sees themselves with their own choice, also without a connection. Without a connection the application knows of nobody else and shows no presence at all, instead of the last one it knew.
- `until` of a status passes in each application by itself.

`@sini` and `@here` reach whoever is online and not `away`, at the moment that the application of the reader decides what to show. The server does not evaluate them, because the answer would have to be stored.

| Race | Why it is right |
| --- | --- |
| removed from the channel while somebody types there | 4: the pass with the `access` event comes first and forgets who may read |
| two devices, one is closed | the count of connections, not a flag |
| the server restarts | everyone is gone with it, and there again when they connect |
| the application is killed | the connection ends after at most 60 s of silence, then the grace. Nobody is there forever |

## 24. Files

Types in `protocol::files`. A file has an ID that the application makes, a purpose (`message`, `task`, `photo`, `emoji`), and is **whole or not there**: only `ready_for`, which the database derives from `finished_at`, lets anything use it.

The bytes are kept as the parts in which they came, each one an object with a random name in the folder of the configuration, through `object_store`. **Parts are never joined**: a range is `offset / 8 MiB`, and there is no moment at which a file is half joined. Names, IDs, and kinds never appear in the folder.

### Requests

All need a session and an active membership.

| Request | Checks in order | Does | Answer |
| --- | --- | --- | --- |
| `POST files` with `NewFile` | 400: the name is not `clean_file_name(name)`, is empty, or longer than `FILE_NAME`; size 0 or above `FILE_BYTES`, for a photo or an emoji above `PICTURE_BYTES`; an unknown purpose; an emoji by someone who may not manage them is 404. The ID is there: R uploads it, else 404; the same name, size, and purpose, else 409; then only `unused_at` is cleared. New: at most 20 unfinished ones of R, 429 without `wait`; the limits of section 27; quota, 507 `over_quota`; the disk, 507 `no_room` | under the lock of the workspace: inserts the row. From here on its whole size counts | `FileState` with the missing parts |
| `GET files/{id}/upload` | R uploads it, else 404 | | `FileState` |
| `PUT files/{id}/parts/{n}` | R uploads it, else 404. `n` is a part, `Content-Length` is `part_size(size, n)`, and `PART_HASH` is there, else 400. There already with the same hash: answers at once, without reading the body. With another one: 409. The disk, 507. A place: 4 at a time for each account, in all its workspaces, and 16 in all, waiting 10 s, else 429 with `wait` 5 | below | `FileState` |
| `DELETE files/{id}/upload` | R uploads it and nothing uses it. Otherwise nothing happens | deletes the rows and condemns the blobs in one transaction, then deletes the objects at once, because they no longer count in the quota. To its end, even if nobody waits for the answer. What fails is left to the cleaning | `Done`, always |
| `GET files/{id}` | below, else 404 | streams | 200, 206, 304, 416 |

**One part.** The body is read into memory with a limit of the exact size, 60 s without progress, and 10 minutes for all of it. That is at most 16 parts of 8 MiB, because of the places. A wrong hash or length: 400, and nothing was written. An answer that comes before the body was read, whatever it says, is only sent once the rest of the body was read and thrown away, because whoever still sends does not hear it. Then, to its end even if whoever sent it hangs up, and with the place held until it is over:
1. Insert a row in `blobs` with a new random name, and **commit**.
2. Write the object under that name, create only, and sync the file and its folder.
3. One transaction under the lock of the row in `files`: the size of the part must still be right, because the upload can have been cancelled and begun again under the same ID with another size; lock the row of the blob, which must not be condemned, and insert `file_parts` with `ON CONFLICT DO NOTHING`. If a row was there already: the other one counts, and this blob goes at once. If all parts are there now: read the first 256 KiB, because a JPEG can say its size late, and set `format`, `width`, and `height` if it is a PNG, JPEG, GIF, or WebP, and `finished_at`. A part that counts clears `unused_at`.

If 2 has no room, or 3 refuses or finds another one, the object and the row go at once. After any other failure nobody knows whether 3 was committed, so they are left to the cleaning.

The disk is nearly full if less than `INUPM_FILES_KEEP_FREE_GB` would be left. The free space is asked with `df -Pk` in `spawn_blocking`, at most every 30 s. If `df` is not there or says something else, only a write that fails for lack of space counts, which is `no_room` as well.

**Who may read a file.** R sees a conversation with a living message that holds it, as its own file that was not removed, or in its quote; or it is the photo of a member now; or it belongs to an emoji, also a deleted one; or R uploaded it and it is not whole or in no message and on no task yet; or a task has it (section 36). One query, read again for every request. An address of a file is worth nothing without a session that may read it.

**How it is sent.** `Range` with one range gives 206; several, or a unit other than bytes, give all of it with 200; outside of the file 416. `ETag` is the ID in quotes, because the bytes behind an ID never change; `If-None-Match` gives 304, `If-Range` is honoured. The parts are read one after the other as the reader takes them, with 75 s without progress as in section 12, at most 8 downloads at a time for a member.

Every answer has `X-Content-Type-Options: nosniff`, `Cache-Control: no-store`, `Content-Security-Policy: default-src 'none'; sandbox`, and `Cross-Origin-Resource-Policy: same-origin`. `Content-Type` is that of `format` if there is one, with `Content-Disposition: inline`. **Everything else is `application/octet-stream` with `attachment`**, SVG and HTML too, whatever the name says. The name stands in `filename*=UTF-8''` percent-encoded, and in `filename` with everything but letters, digits, dot, hyphen, and underscore as `_`.

### Quota

`file_storage.used_bytes` is the sum of `files.size` of the workspace, kept by a trigger in the transaction that adds or deletes a file. `POST files` compares it under the lock of the workspace, so two uploads cannot both take the last room. Unfinished ones count in full: whoever begins can also end. A forwarded file is the same file and counts once.

### Cleaning

Every hour and at the start, in one owned task, in small steps, for each workspace under its lock:

1. **Unused files.** Not in `message_files` or `task_files`, no photo, no emoji: `unused_at` = now if it was empty. Used again: empty. `unused_at` older than 24 hours: delete the row. So an unfinished upload, a file that never made it into a message, and an old photo all go between 24 and 26 hours after nobody needed them. `POST files` for an existing ID clears `unused_at`, which gives another day.
2. **What was deleted 30 days ago.** Messages: a reply, or a message without replies: the row is deleted, and with it files, reactions, pins, marks. A message that still has any row replying to it: body and quote emptied, its rows in `message_files`, `reactions`, `pins`, and `saved_messages` deleted, `emptied_at` set. Replies come first in each run. Rows in `message_files` and `task_files` with `removed_at` older than 30 days. Emoji that no reaction shows, on a message or a comment. The files that nothing holds any more go with 1. No events but for tasks and comments (section 45): it cannot be restored by then, and nothing shows a deleted emoji that a copy still has. A workspace that fails does not hold up the others.
3. **Orphans.** For blobs older than an hour: lock the row with `SKIP LOCKED`, and **then, in a second statement**, look whether a part has it. One statement would look with a picture from before it had the lock. Without a part: set `condemned_at`, commit, delete the object, delete the row. A missing object is as good as a deleted one. One that cannot be deleted stays condemned for the next run, and does not hold up the others.
4. **Objects without a row** cannot come to be. Once at the start the folder is listed, and objects without a row that are older than a day are counted in a warning and left alone: they are not ours.

### From choosing to removing

| Step | In the application | After a crash of the application here |
| --- | --- | --- |
| 1. chosen | the file is in the draft, by its path, or by its bytes in the data folder if it was pasted. The size is checked | the draft has it |
| 2. sent | the message is on the screen with its files, `Sending`. The mint gives each one an ID. **One entry in the queue** with the command, and for each file its path, size, time of change, and state. Saved before anything is sent | the entry is there |
| 3. room | `POST files` for each file | again, with the same ID: the state |
| 4. parts | only those in `missing`, 2 at a time for the application. Before each part the size and time of change of the file are compared; its hash is made from the bytes that are sent | `missing` says which. Nothing is read twice that arrived |
| 5. whole | `missing` is empty for all files | the same |
| 6. renewed | **right before the command** `POST files` for each file once more. If one is unknown or has parts missing: back to 4 | the same |
| 7. the batch | `SendMessage` with the IDs. Only an entry whose files are all whole counts as sendable; it holds up the entries behind it that depend on it, and no others | the batch goes out again with its ID, as always |
| 8. accepted | the entry goes, pasted bytes are deleted, the picture that is shown is kept in the cache | |
| 9. removed | `RemoveFile` or `DeleteMessage`. 30 days later the cleaning | |

An entry with files that is not whole yet does not stop later ones in other conversations. **In its own conversation they wait behind it**, so nobody sees an answer before its question.

- **Cancel** (step 2 to 6): the entry leaves the queue, `DELETE upload` for each file, tried once. What fails is removed after a day.
- **Changed on the disk** meanwhile, or 409: the message says that the file changed, and offers to send it as it is now, with a new ID, or without it.
- **Gone from the disk**: the message says so, and can be sent without it.
- **507, or refused**: the message stays with "try again" and "take back into the draft". Texts and paths are kept.
- A download goes to a temporary file beside its place, with ranges after a break, and is renamed when its length is right.

**The cache.** Pictures of messages, photos, and emoji, by file ID, in `cache/{server}-{account}/` of the data folder, at most 500 MiB for an account. Above that the ones used longest ago go; when one was used is the time of its file, on this computer only. `lost` and `removed` delete what no held record names any more. Signing out deletes all of it (section 18, step 4). Other files are only downloaded where the person says.

### Every crash point of the server

| It dies | What is left | Then |
| --- | --- | --- |
| after the row in `blobs`, before or during the object | a row, maybe half an object | an orphan after an hour. `missing` still has the part, and it is sent again |
| after the object, before the transaction | a row and a whole object | the same |
| after the transaction, before the answer | the part counts | the application sends it again and is told at once |
| during the last part, before the commit | not finished | the last part is sent again |
| in cleaning, after `condemned_at` | a row without use | the next run ends it. No part can take the blob, because step 3 of a part asks for one that is not condemned |
| after the object was deleted, before the row | a row without an object | the next run deletes nothing twice, and then the row |
| after a file row was deleted | its blobs have no part | orphans |

| Race | Why it is right |
| --- | --- |
| the same part twice at once | the primary key of `file_parts`. One counts, the other blob is an orphan |
| two devices of one person finish the last two parts at once | the lock of the row in `files`: the second one sees the part of the first |
| cleaning finds a file unused while a message takes it | both take the lock of the workspace. Taken first: it is used. Deleted first: the message is refused, `unavailable`, and the application begins the upload anew once, because the paths are still in the entry. Step 6 gives it a day, so this needs a day between 6 and 7 |
| two messages with one file | the lock, and `one_message_for_a_file` |
| forwarding while the original is deleted | the lock. Before: the copy has its own row for the file, which now holds it. After: `unavailable` |
| the right to read ends during a download | what was asked for before is sent to its end. Every further range is asked anew |
| the database is restored, the folder is not, or the other way round | they belong together. Back up the database first and the folder after it: then every row has its object. Objects without a row are left alone (4) |

Checked in the source of `object_store` 0.14.3: a local write that may only create goes to `NAME#1` and is then linked to `NAME`, which is atomic. It syncs the file and its folder only `with_fsync(true)`, which the server sets. A crash in between leaves `NAME#1`, which the store hides from a list, so whatever deletes an object deletes that as well.

## 25. Photos, looks, and emoji

- `ChangeProfile` with `Photo { file }`: a file of R, whole, for a photo, that no other member has, else `unavailable`. `Look`: `is_known`, else `invalid`. `Contact`: each text cleaned with `clean_title`, at most `CONTACT`, else `invalid`; nothing checks that it is a real address, because it is only shown. `Availability`: not unknown. `Status`: not blank, at most `STATUS`; an `until` that is past is stored as it is. The same value: nothing. Event: member.
- **The contact is never filled in from the address someone signs in with.** Only that person types it.
- The application decodes a picture itself and writes it anew before it uploads it: a photo as a JPEG of 256 pixels, an emoji as PNG with at most 128 pixels, or as the GIF that it was if it moves. That takes place and camera out of it. The server does not trust that: it reads kind and dimensions from the bytes, and refuses to finish a photo or an emoji that is no PNG, JPEG, GIF, or WebP, or is above `PICTURE_SIDE` pixels, with 400. It never decodes a picture.
- Files in messages are sent as they are, with everything in them. The person chose the file, and others expect the same bytes.
- **Emoji.** `:name:` in a text stays a text, and the application draws what has that name. A reaction names the ID, so it keeps its picture when the name passes to another one. Deleted ones are records with `is_deleted`: old reactions need them. With them a workspace has at most twice `EMOJI`, else `AddEmoji` is `full`; those that no reaction shows go after 30 days. The name is `inupm_domain::emoji_name(name)` exactly, at most `EMOJI_NAME`, else `invalid`.
- Everyone in the workspace, guests too, sees all emoji and all members, so their pictures are open to every member.

## 26. Looking for something

Types in `protocol::search`. Two requests with a body, because the query of an address ends up in logs. Neither words nor counts are ever logged. The PRD limits what is found to what the person may read, so **rights come before everything**, also before counting.

**Folding.** `folded()` in the database and `Query` in the domain do the same: lower case letter by letter, no dot above, final sigma as sigma. `Query::words()` cuts what was typed into words at everything that is no letter and no digit. So `%`, `_`, and `\` are never in a word, and every pattern escapes them anyway.

**Checks.** 400: words longer than `SEARCH`, a `has` that is unknown, `from` not before `until`, words without a letter or digit, nothing asked at all (only for messages). 429: section 27. An author or a place that R does not see finds nothing, as one that is not there.

**Messages.** In one transaction, `REPEATABLE READ, READ ONLY`, with a `statement_timeout` of 5 s:
1. `V(R)`, only conversations, as a list.
2. `workspace_id = $1 AND conversation_id = ANY($V) AND deleted_at IS NULL AND searched IS NOT NULL`, and for each word `searched LIKE '%word%'`, joined with `AND`. Not `LIKE ALL`, which no index serves. A word of one letter only counts at the start of a word: `searched ~ '(^|[^[:alnum:]])x'`.
3. `author_id`, `sent_at`, one place, `file_names <> ''`, `body ~ 'https?://'`, and `thread_id IS NULL OR echo_id IS NOT NULL` for `is_timeline_only`.
4. The page: `ORDER BY sent_at DESC, id DESC`, `FOUND` (30) + 1. The count: `SELECT count(*) FROM (... LIMIT 1000)`, only for the first page; a later one repeats what the application has and answers with 0.

These queries are never prepared for good: PostgreSQL plans each one anew, because the best way depends on the words. Measured with 200,000 messages of 4 to 23 words and 20,000 files, all from the request to the last byte of the answer on a laptop, with everything in memory: 12 to 110 ms for most, up to 170 ms for links and for two words of which one is nowhere, and up to 340 ms for a single letter that is nowhere. `tests/search.rs` measures it again: `cargo test --test search how_long -- --ignored --nocapture`.

What is found comes as whole records, filtered like in a delivery (reactions, quote, project). The application makes the short text and marks the words itself, with `Query::ranges` and `excerpt`.

**Files.** Over `message_files`, joined with living messages in `V`. Each word is in the name of the file **or** in the name of whoever sent it. Without a place, passed on files are left out, or one file would be found many times. With a place they are there, because they were shared there: this is also the list "File" beside a conversation. Of a project: the channels in `V` that are linked to it, if the project is in `V`.

**In the application.**
- `Search` asks 200 ms after the last key. Every question has a number; an answer to another one than the last is dropped. Clearing the words drops the open question.
- **Results never go into the base.** They follow no delivery, so they would grow old there. The page keeps them for as long as it is open, and drops those of a conversation at once when `lost` or `removed` names it. Everything on a result is shown from the result.
- Opening one goes there with `Around` (section 20).
- **Cmd+K** shows channels, people, projects, and tasks from the copy at once, as before, and messages and files from the server below, when they come. **In a conversation** the search asks with its place and `is_timeline_only`, and jumps with `Around`.
- Without a connection: the same places look through what is loaded, and say that only this was looked through. Never as if it were everything.

**Marks in a text.** The server looks through the text as it was typed. The application finds "tebal" in `*te*bal` in its own copy, and the server does not. The other way round a word like `code` between backticks is found by both.

| Race | Why it is right |
| --- | --- |
| removed from a channel while a search runs | rights and texts are one picture. The next `lost` clears what is on the screen |
| a message is deleted between two pages | pages go on from a place, not from a number, so nothing is skipped or doubled. Opening it says that it is not there |
| typing faster than the answers | the number of the question |

## 27. Limits

All in memory, for one process, and gone when it restarts. A bucket holds `burst` and gets `refill` back. What needs more than `burst` at once, as a batch can, waits for a full bucket and leaves a debt, so it is never refused for good. What is counted is a member, unless it says otherwise. The table of buckets is bounded: a full one is forgotten, because it is the same as none.

| What | Most | Above it |
| --- | --- | --- |
| commands | burst 600, refill 10 a second. Counted before a batch runs, a repeated one too | 429 with `wait`. The queue waits and tries again by itself |
| the time that a batch had the lock (section 3) | each 10 ms count as one command. What is above the number of commands in the batch is taken from the same bucket afterwards, also after a refusal, as a debt if need be | the next batches of this member wait |
| `CreateChannel` and `StartChat` | burst 20, refill 20 an hour. Counted only if the batch was accepted and really made something | the same |
| `POST files` for a new ID | burst 100, refill 10 a minute | 429 with `wait` |
| parts at a time | 4 for an account, and 16 for the server | waits 10 s, then 429 with `wait` 5 |
| downloads at a time | 8 | 429 with `wait` 2 |
| searches | burst 20, refill 2 a second, 4 at a time for a workspace, and half of the connections to the database for all together | 429 with `wait` |
| `Load` | 8 that wait on a connection, 2 of one and 16 of all in a pass | `ComeBack` |
| `Typing` | one in 2 s for a connection | dropped |
| connections of a member | 32, as before | 503 |

| Size | Most |
| --- | --- |
| a message, in characters | 20,000 |
| files in one | 10, each 500 MiB |
| different reactions to one | 50 |
| pins in a conversation, saved messages of a person | 200, 1,000 |
| people in a group | 50 |
| emoji that are not deleted, and with the deleted ones | 500, 1,000 |
| unfinished uploads of a member | 20 |
| files of a workspace | `INUPM_FILES_QUOTA_GB` |
| shared projects, also archived | 500 |
| living statuses, fields, templates of a project, options of a field | 50, 50, 100, 100 |
| statuses of a project, options of a field, with the deleted ones | 1,000, 1,000. Only the server knows these |
| tags that are not private, or those of one person: living, and with the others | 1,000, 5,000 |
| a name of a status, field, option, tag; of a project or template, in characters | 24; 40 |
| a step, a text in a field, a comment, in characters | 500, 500, 20,000 |
| tags, helpers, steps, parts, relations, files, comments of a task | 50, 50, 200, 200, 100, 50, 5,000 |
| tasks in one `CreateTasks`, plans in a template | 500 |
| all texts of a template, in characters | 500,000 |

`CreateTasks` counts as one command for each of its tasks. The two searches of section 44 share the bucket of the others, and the new loads count as `Load`.

What the application holds is bounded too: 500 messages for a timeline that nobody looks at, 20 closed threads, 200 pieces of pins and saved messages, 100 aliases, 100 of tags, comments of 20 closed tasks, 500 MiB of pictures. A timeline that someone scrolls through grows until they leave it.

## 28. Configuration of step 3

All three are optional, so an `.env` of step 2 still starts the server.

| Variable | Rule | Without it |
| --- | --- | --- |
| `INUPM_FILES` | a folder. It is made if it is missing, with `0700`. The server does not start if it cannot write there, or if others can read it | `files` in the folder where the server was started, which the root `.gitignore` names |
| `INUPM_FILES_QUOTA_GB` | a whole number from 1 on: GiB for each workspace | 10 |
| `INUPM_FILES_KEEP_FREE_GB` | a whole number from 0 on: GiB that stay free on the disk | 2 |

Only the user of the server may read, write, and enter the folder: with any right for others the server does not start.

Uploads need a proxy that lets through requests of 8 MiB and does not gather them first. The database user must be allowed to `CREATE EXTENSION pg_trgm`, which every owner of a database is. The database must be UTF-8 and PostgreSQL 17 or later, because `folded()` uses the collation `pg_c_utf8`.

## 29. From the domain to the wire

What each side of a feature is called in `crates/domain`, and what changes there. Everything that a local workspace does stays as it is.

| Feature | Domain now | On the wire | What has to change |
| --- | --- | --- | --- |
| channels | `create_channel`, `edit_channel` with `ChannelSettings`, `set_manager`, `set_channel_project`, `set_archived`, `join_channel`, `leave_chat`, `add_people`, `remove_person` | `CreateChannel`, `ChangeChannel`, `SetManager`, `AddToChannel`, `RemoveFromChannel` | the diff finds them. `check_channel_name` looks only at open channels and one's own on a server. `ChatLine::Described` without words, and `Project` without a project, need a sentence of their own: `convert::line` leaves them out until then |
| browsing | `visible_conversations`, `browse.rs` | conversations in `V`, with an empty tail if not joined | entering one asks for `Latest` |
| direct, groups | `start_chat`, `direct_with`, `group_with`; `ConversationKind::Direct(other)` | `StartChat`; kind `direct`, and the other one is whoever of `members` is not me | names of both are derived from the members. `can_leave` for a group needs three people on a server |
| is anything said | `Conversation::is_started` | | also true if `floor` > 1. Otherwise a chat whose tail is empty would disappear |
| messages | `Conversation.messages` | the stretch that is in view, tail or island | `Conversation.window: Option<{ from, is_end, is_loading }>`, which no local workspace has. `timeline.rs` draws the beginning only with `from` = 1 |
| threads | `Message.replies`, `said_in`, `twin`, `locate`, `reply_also_in_chat` | `reply`, `replies`, `echo` | a `reply_count` and authors beside the list: `timeline.rs`, `message_row.rs`, `thread.rs`, and `app/threads.rs` count with `replies.len()` today |
| bell, page of threads | `follows`, `set_followed`, `unread_replies`, `see_replies`, `seen_until`, `followed_threads` | `ThreadMark`, `FollowThread`, `MarkThreadRead`, `Load::Threads` | `follows` and the counts come from the record on a server. `seen` is a position there |
| read marks | `first_unread`, `mine.is_kept_unread`, `mark_unread`, `mark_unread_from`, `enter`, `leave` | `ReadMark`, `MarkRead`, `MarkUnread` | `Conversation.unread`, section 22 |
| edit, delete | `edit_message`, `delete_message`, `restore_message`, `is_deleted` | `EditMessage`, `DeleteMessage`, `RestoreMessage`, `Deleted` | |
| reactions | `ReactionKind`, `toggle_reaction` | `Emoji::Drawn` for the six, `Plain`, `Custom` | |
| pins, saved | `Pin { path, by, order }`, `Saved`, `pin`, `unpin`, `save`, `unsave`, `restore_*` | `Pin`, `Saved`; the order is `at`, then the ID | the message may not be here: `pins()` and `saved()` return marks, and the panel shows a row that loads |
| forwarding | `quote_of`, `forward`, `Quote.source` | `NewMessage.forwards`, `Quote` | `source` is an `Option`. The view of the queue fills the quote from what is on the screen |
| who writes | `Company.typing`, `typing_in(TalkPlace)` | `ServerFrame::Typing` | set by `Remote`, never stored |
| who is there | `Member.presence`, `set_my_presence`, `set_my_status` | `Presence`, `Availability`, `Status` | `Presence::Offline` from the frame |
| profile | `set_my_look`, `set_my_contact`, `set_my_photo`, `remove_my_photo` | `ChangeProfile` | wishes. `Member.photo` is a `Picture` with bytes: from the cache, by file ID |
| files | `Attachment { id, name, size, source }`, `FileSource`, `remove_file`, `restore_file`, `find_files` | `File`, `RemoveFile`, `RestoreFile`, `FileSearch` | `FileSource::Server`, and an optional path in the cache. `ui/files/access.rs` opens through `Remote` |
| emoji | `CustomEmoji`, `add_emoji`, `delete_emoji`, `restore_emoji` | `CustomEmoji`, `AddEmoji`, `DeleteEmoji`, `RestoreEmoji` | `Permission::ManageTeams` and `Permission::ManageEmoji` have the same access and a capability each |
| search | `Query`, `MessageFilter`, `find_messages`, `find_shared_files`, `Conversation::find` | `MessageSearch`, `FileSearch` | days become times in the zone of the workspace. Documents and goals are looked for only in a local workspace, comments as section 44 says |

**IDs.** `ConversationId`, `FileId`, and `EmojiId` in a server workspace come from the mint, like messages. The counters stay for local ones.

**Shared rules**, called by both sides and changed only together: `Access::may`, `channel_name`, `prefix_of`, `emoji_name`, `FileKind::of`, `called`, `Query::words`, and everything in `protocol::limits` and `protocol::files`.

**Hidden** in step 3 (section 46 says what still is), because no server had them: teams, tasks from messages and in them, scheduled messages, the inbox and its badge, documents, calls, meetings, goals, approvals, automation, apps, the office. Muting and quiet hours stay on the device.

## 30. Who builds what

Each side has two parts, the second after the first. The two sides never need to ask each other: what this document and the protocol say is the seam.

**Capabilities.** The server announces a capability in the change that makes all of it work. `STEP_2` plus what is in the table, and after server B exactly `STEP_3`. The application hides what is not announced, so any two versions of the two sides fit together.

| Part | Builds | Announces |
| --- | --- | --- |
| server A | sections 20 to 23; every command but those of B; `Availability`, `Status`, `Contact` in `ChangeProfile`; counts and roots in `news.rs`; the limits for commands and typing; cleaning, step 2, without files | `Channels`, `DirectMessages`, `Threads`, `Reactions`, `Pins`, `Forwarding`, `Typing`, `Presence`, `Contact` |
| server B | sections 24 to 26, 28; `files` in `SendMessage`; `RemoveFile`, `RestoreFile`; `Look`, `Photo`; emoji, and `Emoji::Custom` in `React`; all of cleaning; the other limits | `Files`, `Look`, `Photo`, `Emoji`, `Search` |
| app A | sections 20 to 23 with their views; `aliases`; the way to send frames; the diff and write of section 7 without files | |
| app B | section 24 from choosing to the cache; section 25, 26, with their views; the side "File" | |

### Server: seams

| File | A | B |
| --- | --- | --- |
| `src/workspaces/change.rs` | `Change.replaced`, the map of section 21, stored in `commands.replaced` | adds arms to `run` |
| `src/chat/messages.rs` | `send(change, &NewMessage)`: refuses `files` as `unsupported`, writes everything else, and never writes `file_names`. `Quoted::find` refuses an original without words | removes the refusal, and adds two calls in `src/files/attach.rs`. The check and the names come **before** `append`, as a new field of `New`, because of `a_message_says_something`. The rows in `message_files` come **after** it, because of their foreign key |
| `src/chat/records.rs` | reads messages in one place, `load_messages`, with replies, quote, and reactions. `files` stay empty | adds `files::of_messages(ids)` there |
| `src/chat/{channels,chats,threads,reactions,keep,marks,counts,windows,talks}.rs` | new, one for each. Who is in a conversation: `members.rs` | `Emoji::Custom` in `reactions.rs` |
| `src/sync/events.rs` | the four new kinds, in `push` and in `parse` | |
| `src/sync/news.rs` | personal records: `What::Mark` becomes `What::Personal(RecordKey, MemberId)`; `content` with `from` | emoji in the workspace scope |
| `src/sync/{hub,loads,ephemeral}.rs`, `sender.rs`, `live.rs` | loads and frames without a number | |
| `src/sync/mod.rs` | `CAPABILITIES`: what is announced | adds its five there, which makes it `STEP_3` |
| `src/sync/forget.rs`, `src/cleaning.rs` | deleted messages after 30 days | files and blobs |
| `src/limits.rs` | the buckets, with commands, channels, typing | uploads, downloads, searches |
| `src/files/`, `src/search/`, `src/api/files.rs`, `src/api/search.rs`, `src/chat/attached.rs`, `src/workspaces/emoji.rs` | | new |
| `src/workspaces/{people,managing}.rs` | `availability`, `status`, `contact` | `look`, `photo` |
| `src/config.rs`, `.env.example`, root `.gitignore`, `AGENTS.md`, `Cargo.toml` (`object_store`, `futures-core`) | | all of it |
| `migrations/` | `0003` is there for both. What is missing goes into `0004` | |

Until A and B are done, whatever is not built answers `unsupported`: the last arm of `run`, the check at the top of `send`, `_` in `change_profile`.

### Application: seams

| File | A | B |
| --- | --- | --- |
| `domain/src/sync/base.rs` | becomes `base.rs` and `lanes.rs`: tails, islands, pieces, reasons, marks. `put` keeps the four new kinds | emoji |
| `domain/src/sync/mod.rs` | `load(&mut self, Want) -> Option<(u32, Load)>`, `page(&mut self, root, Page) -> Result<Step, Mismatch>`, `hold(ids)`, `look(lane, Tail \| Island)`, `replaced(..)` | |
| `domain/src/sync/{view,diff,write,convert}.rs` | everything but files | the fields for files. The diff leaves out a message whose files are not whole, and `queue.rs` holds it back |
| `domain/src/sync/queue.rs` | `take_out` with conversations; `renamed(from, to)` | `Entry.files: Vec<Upload>`, with `#[serde(default)]`, and "sendable" |
| `domain/src/sync/file.rs` | tails, `aliases`, both with `#[serde(default)]`. `FORMAT` stays 1: a copy of step 2 opens, `RECORDS` makes it load again | |
| `app/src/remote/network.rs` | a bounded queue of 16 `ClientFrame`s into the thread of the socket, which writes between two reads: a read timeout of 200 ms while something waits. It ends with the connection | |
| `app/src/remote/line.rs` | `Page`, `Typing`, `Presence`; loads that wait, asked again after a new connection if their view is still there | |
| `app/src/remote/{uploads,cache,find}.rs` | | new. `uploads` gives `Upload` its progress, `find` answers with the number of the question |
| `Conversation`, `Message` in the domain | `window`, `unread`, `reply_count` | `FileSource::Server` |
| views | `chat/{timeline,thread,message_row,header}.rs`, `channels/`, `app/{threads,pins}.rs`, `shell/{threads,keep,kept_panel,server}.rs` | `ui/files/`, `files/list.rs`, `search/view.rs`, `chat/find.rs`, `app/{switcher,custom_emoji}.rs`, `shell/search.rs`, `settings` |
| `domain/src/access.rs` | | `ManageTeams`, `ManageEmoji` |
| `locales/` | `server.why_taken`, `server.why_full` are there. Better ones say which name | texts for 507, for a changed or missing file, for searching without a connection |

Tests that both sides owe each other: the model server in `domain/src/sync/tests/server/` answers `Load` as section 20 says, and the small application in `backend/tests/common/` applies pages as it says. Both are written from this document alone, and `scripts/two_apps.py` shows whether both read it the same way.

## 31. Projects, and the private one

Types in `protocol::{projects, tasks, work}`, tables in `0004_tasks.sql`. Sections 31 to 47 are step 4. For every command in them, section 3 holds as it is: cleaned values, `unsupported` and `invalid` first, then `unavailable`, then `taken` and `full`. What is missing, deleted, someone else's, and forbidden is `unavailable`, with nothing to tell them apart.

- **set up in P**: work in P (section 3), and R is no guest. For statuses, fields, and templates. Everyone sets up their own private project.
- **manage P**: P has no keeper, and R is no guest. Also if P is archived.

| Command | Needs | Does | Events |
| --- | --- | --- | --- |
| `CreateProject` | `invalid`: name blank or above `PROJECT_NAME`, prefix not 2 to 5 of `A` to `Z`. R is no guest, the ID is free. `taken`: a shared project has the name (whatever its capitals) or the prefix, archived or not, or it is `private_prefix`. `full`: `PROJECTS` | the project with the five standard stages, IDs `project * 10 + kind` | project |
| `ChangeProject` `Name` | manage P, not archived. `taken` as above | the name | project |
| `ChangeProject` `Archived` | manage P. Closing the last shared one that is open: `unavailable` | the field. Tasks, links, and channels stay as they are | project |

`only_if` as in `ChangeTask`, here and in every command that has one: another field is `invalid`, another value than the one there means that nothing happens. The same value: nothing.

**Order.** Shared projects stand in the order of their IDs, so in the order they were made, and the private one stands last. That is what the application shows without a server. Nobody can move one, and none has a colour, because the application has neither.

**A prefix never changes.** Old keys in messages would mean nothing.

**Pribadi.**
- Everyone has exactly one: `keeper` in `projects`, one for each person. `found` and joining make it in the transaction that makes the member (`Company::project(.., Some(member))`). The migration made it for everyone who was there, also for those who left. Bringing someone back finds the old one.
- It is called `Pribadi` in the table. The application shows its own word for it wherever `is_private` is set.
- Making it has no event: only the one who comes may see it, and they load a snapshot.
- It is never renamed or archived, no command makes one, and no channel is linked to one.
- All of them have the same prefix, `workspaces.private_prefix`, and no shared project ever gets that one (`prefixes_stay_apart`). A private project with a prefix of its own would make `taken` tell others about it. `PR` for most; `PB` if the first project of a new workspace took `PR`.
- `dev-seed` must go on working on a database of step 2, because `tests/keeping.rs` does that: `Company::member` and `Company::project` must not name a column of `0004`.

| Race | Why it is right |
| --- | --- |
| two make a project with the same prefix or name | the lock. The second one hears `taken`, and keeps its text. An index says it again |
| two archive the last two projects | the second one sees one open project and hears `unavailable`. `keep_one_project_open` says it again |
| a project is archived while someone works offline in it | their batch is refused, the texts are kept (section 8) |

## 32. Statuses

| Command | Needs | Does | Events |
| --- | --- | --- | --- |
| `AddStage` | set up in P, the ID is free, a kind that is known, name not blank and at most `LABEL_NAME`, `after` is a living stage of P. `taken`: a living one of P has the name. `full`: `STAGES`, and 1,000 with the deleted ones | the stage behind `after`, or first | project |
| `ChangeStage` | set up in its P, not deleted. `Name` as above; without a name it is called what its kind is called | the field | project |
| `PlaceStage` | the same, `after` fits and is another one | its place | project |
| `DeleteStage` | the same. `into` is another living one of P, itself: `invalid`. The last living one for new work or for finished work: `unavailable` | below | project, every task that moved and is not deleted |
| `RestoreStage` | set up in its P, deleted at most 30 days ago. `full` | below | the same |

`place` is a dense order of all stages of a project, also deleted ones. One `UPDATE` sets them all, because the uniqueness is checked at the end of a statement.

**`DeleteStage`**, in this order:
1. `deleted_at`, `replaced_by = into`.
2. Every task with this stage, **also deleted ones**, gets `into`, and a row in `stage_leavers (stage, task, into)`. So every task always has a living stage (`a_task_has_a_living_stage`), and a task that comes back needs no other rule.
3. Each living one of them gets an entry in its history, and goes on or back in its series if the kind changed to or from done (section 39).

**`RestoreStage`**:
1. Clears both columns. If its name is taken by now it becomes "name 2", as `numbered_name` in the domain does it.
2. Every task in its rows of `stage_leavers` that still has `into` goes back, with steps 2 and 3 above the other way round. The others moved on, and stay.
3. Deletes the rows.

Whenever a command gives a task another stage (`ChangeTask`, `MoveTask`), its rows in `stage_leavers` go: from then on the choice is somebody's. The two commands above do not do that, so "deleted into B, then B deleted into C" is taken back in the order B, then the first one. In the other order the tasks stay in C until B is back, and then they are in B.

**Twice.** Deleting what is deleted and restoring what is there is accepted and changes nothing, here and for fields, options, tags, steps, and tasks. Two people meant the same.

| Race | Why it is right |
| --- | --- |
| Rani deletes a status, Dewi puts a task into it | Dewi first: her task moves with the others. Rani first: Dewi is refused with `unavailable`, and the screen shows the stage that the server gave |
| two delete the last two statuses for new work, each into the other | the second one finds `into` deleted: `unavailable`. `keep_stages` says it again |
| a status is restored while someone moved one of its tasks | their choice deleted the row of `stage_leavers`, so the task stays |
| `finished_at` when the tasks of a done status are moved to one that is not, and back | the time begins anew. A trigger sets it, and it follows the kind of the stage only |

## 33. Fields

| Command | Needs | Does | Events |
| --- | --- | --- | --- |
| `AddField` | set up in P, the ID and those of the options are free, a kind that is known, options only for a choice (else `invalid`), names as in section 32. `taken`: a living field of P, or two options, have the same name. `full`: `FIELDS`, `OPTIONS` | the field behind the others | project |
| `ChangeField`, `PlaceField` | set up in its P, not deleted | the name or `is_shown`; the place | project |
| `DeleteField` | the same | `deleted_at`. The values stay in the table, and in no record | project, every living task with a value in it |
| `RestoreField` | set up in its P, deleted at most 30 days ago. `full`. A name that is taken becomes "name 2" | clears it | the same |
| `AddOption`, `ChangeOption`, `DeleteOption`, `RestoreOption` | set up in the P of the field, the field is not deleted, the same rules for names. `AddOption`, `full`: `OPTIONS`, and 1,000 with the deleted ones | the option. Tasks keep the ID of a deleted one, and the application shows nothing for an ID that is in no field | project |
| `ChangeTask` with `Value` | work in P, the field is a living one of the P of the task, `kind()` of the value is its kind (else `invalid`), text cleaned with `clean_title`, not blank, at most `FIELD_TEXT`. An option is a living one of the field. A person is active | the value. `None` deletes the row. A checkbox without a tick is no row | task |

`after` of a field, and of a step, may be a deleted one. It still has its place, and an application that was offline may not know that it is gone.

Each field is one thing for "the last one wins": `TaskField::is_same_field` compares the ID of the field too. The kind never changes, so no value has to be turned into another one. The database checks the kind, and that the option belongs to the field.

A value in a field of another project, where the task was before, counts as none for `to` and `only_if`. Otherwise whoever sees the task now could try values until the answer is another one, and so read what it says in Pribadi. Taking off such a value changes nothing, whether there is one or not.

| Race | Why it is right |
| --- | --- |
| a field is deleted while someone fills it in | filled in first: the value is there if the field comes back. Deleted first: `unavailable` |
| two fill in different fields of a task | two rows, two commands. Both stay |

## 34. Tags, and one that two people make

A tag belongs to the workspace, or to one person as long as only private tasks ever had it. A task keeps the ID that was put on it, and the tag says what that means: itself, nothing (`Deleted`), or another one (`MergedInto`). So deleting, merging, and taking either back is **one event**, however many tasks have the tag. **Meant by T**: follow `MergedInto` until a tag that has no fate, or nothing.

| Command | Needs | Does | Events |
| --- | --- | --- | --- |
| `CreateTag` | R is no guest, the ID is free, name not blank, at most `LABEL_NAME`. `private_in` is missing or the private project of R. `full`: `TAGS`, `TAGS_EVER` | below | tag |
| `ChangeTag` | R is no guest, and sees the tag, which lives. `Name` `taken`: another living one that R sees has it | the field, then **settle** | tag |
| `MergeTag` | R is no guest and sees both, both live, the same twice is `invalid`. A shared one into a private one: `unavailable` | `merged_into`. Merged into this one already: nothing. Then settle | tag |
| `DeleteTag` | R is no guest and sees it. A merged one: `unavailable` | `deleted_at`. Deleted: nothing. Then settle | tag |
| `RestoreTag` | R is no guest, sees it, deleted at most 30 days ago. `from` says what is taken back: that it was merged into this one, or without it that it was deleted. If that is not how it is: nothing | clears it. If its name is taken by now, it is merged into the one that has it, because two people meant the same word. Then settle | tag |
| `TagTask` | work in P, the task is there, R sees the tag. Putting on: it means a living one. `full`: `TASK_TAGS` | the row, or no row. `before` says the place, also of one that is there. Already so: nothing | task, and the tag if it became shared |

**`CreateTag`**, step by step:
1. A living shared tag has the name (`folded`): that is the tag. `replaced_tags` gets `{ from: id, to: its ID }`.
2. Otherwise a living private one of R has it: that is the tag. Without `private_in` it becomes shared (`keeper_id` = none), and others hear of it for the first time.
3. Otherwise a new row.
4. From here on every tag in the batch goes through the map, as conversations do (section 21). The map is stored in `commands.replaced_tags`, so a repeated batch gets the same answer. The colour of the one that was there stays.

**Private tags.** Their record is in the scope of the private project, so nobody else gets it, and no refusal depends on it: `taken` looks only at what R sees.
- Put on a shared task (`TagTask`, `CreateTask`), a private tag of R becomes shared. The application has asked its person nothing special: putting it there is what says it.
- When a task leaves Pribadi, each of its tags is replaced by the one it means; what means nothing goes; what is still private becomes shared. So the old name of something merged is not told.
- What is shared stays shared. Others have seen it.
- **Settle a name**: if a living shared tag has the name N, every living private tag with N, of anyone, is merged into it. If none has it, every private tag that is called N and merged into a shared one that no longer lives under N lives again. Run it for each name that a command gave to or took from a shared tag. So nobody ever sees two living tags with one name, and a private tag comes back when the shared one of that name goes. Only the keeper gets the event. Of several private ones of a person with that name, one lives again, and the others are merged into it.
- A private tag that becomes shared needs room among the shared ones: `full` (`TAGS`, `TAGS_EVER`) also for `TagTask`, `CreateTask`, and `MoveTask` out of Pribadi. `RestoreTag` is never refused for room, because `TAGS_EVER` bounds it.
- On a shared task a private tag that is merged stands as the one it means, so that its own ID is not told. On a private task the ID stays that was put on it.
- `TagTask` with `before` = `tag` is `invalid`. The history gets an entry only if what the tags of the task mean changes: a second tag that means the same adds none.

The application does the same as with `replaced` (section 21, "What the application does"): it renames the ID in the queue, in the base, in tasks, templates, drafts, and filters, and keeps the pair in `tag_aliases`, the last 100. A tag that no task on the screen has can lose its name to another one in the application ("outnamed"). On the wire that is `MergeTag` of the unused one, before the command that needs the name.

| Race | Why it is right |
| --- | --- |
| two make "rak" and "Rak" at once | the lock. The second one gets the ID of the first, and its tasks have that one. The index says it again |
| offline, a tag is made and put on ten tasks | one batch or several: `aliases` go on after the first answer, and each batch after it is renamed in the queue before it is sent |
| Rani merges A into B, Dewi puts A on a task | Dewi first: her task shows B. Rani first: A means a living one, so it is put on and shows B |
| Rani merges A into B, Dewi B into A | the second one finds one of them no longer living: `unavailable`. `tags_end_somewhere` says it again |
| Rani deletes a tag, Dewi puts it on a task | Dewi first: it means nothing there, until it is restored. Rani first: `unavailable` |
| undo of deleting after someone made the same name anew | the old one is merged into the new one. All tasks of both have it |
| two add different tags to one task | two rows. Neither sends a list |

A guest sees the names of all shared tags, also of those on tasks that they do not see (section 12).

## 35. Numbers, old keys, and the order of tasks

`CreateTask` and `CreateTasks` take everything of `NewDetails` with the checks that the single commands have (work in P, tags, values, helpers, steps, files, whole). A step has an owner who fits, `STEPS`, `STEP`. Somebody or a tag twice counts once; a field twice is `invalid`. `repeat` on a task that is created as done counts as none. `origin` never refuses anything: if R does not see it, the task was simply created.

**Numbers.** `projects.last_number` + 1, for a new task and for one that comes into the project for the first time, whole first, then its parts in the order of their ranks. It never goes down. Every pair (project, number) that a task ever had is a row in `task_keys`, written by a trigger. The key of the table is the pair, so it can never mean another task, and one task has one number in a project for good: coming back gives the old one.

**Old keys.** `TaskDetails.former` has every pair but the present one, by `left_at`, of projects in `V(R)`. Looking for a task by a key, and opening one from a text, look at both, as `score_tasks` does. The application needs no request for that: a task that R sees is in the copy, and an old key of a task that R does not see finds nothing.

**The guess.** Until the answer, a new or moved task has the highest number that the application knows in the project, plus 1. The delivery corrects it. Nothing else may use a guessed key: `Link` and `Share` send IDs.

**Order.** `rank` of section 3 stays: one order for all tasks of the workspace, `PlaceTask` for one. Parts have no order of their own: they stand among each other as their ranks do. Steps and fields have the same kind of `rank` inside their task and project, with `Rank::between` and a new numbering if there is no room. Deleted ones keep theirs, so they come back to their place. Statuses have a `place`, because there are few.

| Race | Why it is right |
| --- | --- |
| two create a task in one project | the lock: two numbers |
| Rani moves A behind B, Dewi moves B to the top | both happen, one after the other. A stands where B was when Rani's command ran |
| both reorder the steps of a task offline | each `PlaceStep` moves one step and names its neighbour, never a whole list. A neighbour that was deleted meanwhile still has its place |
| `after` was refused or never arrived | a step or field that names an unknown one is `unavailable`. The queue takes it out with what it depends on (section 8) and gives it the `after` of that one |

## 36. Helpers, steps, comments, and files

| Command | Needs | Does | Events |
| --- | --- | --- | --- |
| `SetHelper` | work in P, the task is there. Adding: the member is active, and the keeper if P is private. `full`: `HELPERS` | the row. The owner can be one, and counts as none while they own it. Already so: nothing | task |
| `AddStep` | work in P, the task is there, the ID is free, text as a title and at most `STEP`, the owner fits, `after` is a step of the task, also a deleted one. `full`: `STEPS` | the step | task |
| `ChangeStep`, `PlaceStep` | work in the P of its task, both are there, the value fits | the field, the place | task |
| `DeleteStep`, `RestoreStep` | the same; to restore, at most 30 days ago. In a private project a step whose owner is someone else comes back without one | `deleted_at` | task |
| `AddComment` | work in P, the task is there, the ID is free, body or files, at most `COMMENT` characters and `FILES` files, `answers` is a living comment of the task. `full`: `COMMENTS` | `position` = `last_comment` + 1 | comment, task |
| `EditComment` | work in P, R wrote it, both are there, body not blank unless it has files | body, `is_edited` | comment |
| `DeleteComment`, `RestoreComment` | work in P, the task is there, R wrote it; to restore, at most 30 days ago, and `full`: `COMMENTS` | `deleted_at`. Position, files, reactions, and the answers to it stay | comment, task |
| `ReactToComment` | work in P, both are there, the rest as `React` | the row | comment |
| `AddTaskFiles` | at least one file, none twice (else `invalid`). Work in P, the task is there. Each file: for a task (`FilePurpose::Task`), ready, uploaded by R, on no task yet. `full`: `TASK_FILES` | rows without a comment | task |
| `RemoveTaskFile` | of the task: work in P, whoever added it, as `can_remove_file` in the domain and section 6.5 of the PRD. Of a comment: R wrote it, it is there, and words or another file stay | `removed_at`, and `file_names` of the comment | task, or comment |
| `RestoreTaskFile` | the same, removed at most 30 days ago. Of the task, `full`: `TASK_FILES` | clears it | the same |

`RestoreStep` is `full` too. A step that lost its owner that way is written down as added.

"Make a task of this step" is `CreateTask` with the text, the owner, and the day of the step, and `DeleteStep`, in one batch. As a subtask with `whole`. Undo is `DeleteTask` and `RestoreStep`.

A comment follows its task. Its record says in which project the task is, and nothing else decides who sees it. When a task is deleted or moves, **no event** is written for its comments: the application drops them with the task, or takes the project from it. Because of that a comment is never left out of a delivery for being in a project that was just gained, and its removal is told to everyone who sees one of its projects: a task can come there from a place where they held its comments. A mention in a comment is only its text; telling the person about it is step 5.

**Files.** Uploads, quota, and the cache are those of section 24, with `FilePurpose::Task` (up to `FILE_BYTES`). R may download a file if a living task in `V(R)` has it, itself or in a living comment, and it is not removed there, besides the reasons of section 24. `IS_USED` in `files/cleaning.rs` must look at `task_files` too, also at deleted tasks. A duplicate has the same file with `is_copy`: no second upload and no more room, and the bytes stay until the last task lets go.

| Race | Why it is right |
| --- | --- |
| a comment on a task that is being deleted | first: it goes and comes back with the task. After: `unavailable`, and the words are kept in `unsent` |
| an answer to a comment that is being deleted | after: `unavailable`. First: the answer stays, and says that the other one is gone |
| two tick the same step | the second one changes nothing: no entry in the history |
| Rani makes someone a helper, Dewi takes another one off | two rows |

## 37. Parts and relations

**Parts.** `ChangeTask` with `Whole`: work in P, both tasks are there and in one project, not itself (`invalid`), the task has no living parts, the whole is no part of a living task. `full`: `PARTS`. `CreateTask` with `whole` the same.

A whole that is deleted counts as none: `whole` is still in the record, and the application shows the part by itself. If that whole comes back, so do its parts. **What stands in the way and is deleted lets go**: before a task gets a part, its own `whole_id` is cleared if that whole is deleted; before a task becomes a part, its deleted parts lose their `whole_id`. So `a_whole_is_no_part` (one level, one project) always holds in the table and never refuses what a person can see to be possible.

The history of the part gets `Whole`, that of each whole `PartAdded` or `PartRemoved`. A task that is made as a part has `Created` only, and its whole gets `PartAdded`. `RestoreTask` of a part whose whole is there and `full`: `full`. `only_if` with `Whole` compares what the record names, so also a whole that is deleted. Both sides are events, so both records are sent.

**Relations.** One row for a pair, the lower ID first. `Relate`: work in the P of both, both are there, not itself (`invalid`), **both private or both shared**. `full`: `RELATIONS` for either one, counting only those to tasks that are there. A circle: `unavailable`. Events: both tasks.

**No circle.** A task waits for another one if a row says so and both are there. Before `Relate` writes, one recursive query goes from the new blocker along everything it waits for, leaving out the row of this very pair. If it reaches the waiting one: `unavailable`. `related` never makes a circle. A done task counts, as in the domain.
When a task comes back (`RestoreTask`), rows that were decided meanwhile are newer: each blocking row of the task that would close a circle is deleted, in the order of the other IDs, looking again after each one. `nothing_waits_for_itself` looks at the end of the transaction, whatever the way.

A relation is there for the application if either side says so and both tasks are in the copy. The server fills in `relations` of a task with the pairs whose other project is in `V(R)`, also if that task is deleted, so deleting a task changes no other record.

| Race | Why it is right |
| --- | --- |
| Rani: A waits for B. Dewi: B waits for A | the lock. The second one runs into the first: `unavailable`. The same for a circle of many |
| A becomes a part of B, B a part of C | the second one is refused: B has a part, or is one |
| A joins B while B is deleted | B is not there: `unavailable`. The other way round: A stands alone and rejoins if B comes back |
| join as a part, and get a part, at once | the same check from both sides, one after the other |

A refusal because of a circle can come from tasks that a guest does not see (section 12).

## 38. Moving to another project

`MoveTask { task, to, from }`: work in both projects, the task is there. `to` = `from`: `invalid`. The task is not in `from`: nothing, so an old undo never moves it away from where somebody put it since. Into a private project: below.

1. A part that is moved by itself leaves its whole, with the entries of section 37. A whole takes its living parts along, in one `UPDATE`. Its deleted parts lose their `whole_id` and stay.
2. The number: the one from `task_keys` if the task was there before, else the next one.
3. The stage. Let `left` and `landed` be `left_stage_id` and `landed_stage_id` of the row of `to`, if there is one. If the task still has `landed`, or the one that replaced it (`replaced_by`, as far as it goes), or if `left` has the kind of its present stage: `left`, or the one that replaced that. A move never finishes a task or opens it again: if `left` is done and the present stage is not, or the other way round, it does not count. Otherwise the first living stage of the same kind, or if there is none the one `stage_for` in the domain takes. Both columns of the row of the old project are set, with `left_at` = now.
4. Values stay in the table. They are in the record only while their field is one of the present project, so they are there again after coming back.
5. Relations stay, unless only one of the two is private now: then the row is deleted.
6. Tags as in section 34 when it leaves Pribadi. Rows in `stage_leavers` go.
7. One entry `Project` for each task that moved. Nothing about its status, nor about a relation that was dropped, because nobody chose those.

Events: each moved task with its old and new scope; the whole that it left; every living task that is related to one of them, because `Relation.project` changed; every living message with a link to one of them, because `TaskLink.project` did.

**Into Pribadi.** Only by the keeper, and only what nobody else had to do with, as `can_be_private` in the domain. For the task and each of its living parts: R owns it, no one else is a helper, owns a living step, added a file that is there, wrote a living comment, or is `changed_by` in its history; it has no relation to a living task; no living message is about it. Otherwise `unavailable`. Afterwards deleted messages lose their link to it, relations to deleted tasks are deleted, and deleted steps keep their owner until they are restored (section 36). Three triggers look at the end of the transaction that nothing private is named elsewhere.

**Out of Pribadi.** Everyone who sees the new project now sees the task with its description, steps, comments, files, and tags. They do not see what its history says about the time before (section 40), nor its private key.

What hangs on the task needs no step of its own: comments, history, and files ask the project of the task each time. Readers who lose sight of it get its key in `removed`, and the application drops the task, its comments, its history, and the files that nothing else names.

**Undo** is `MoveTask` back, with `from` = where it was put. Number and stage come back by the rules above, and a part gets `Whole` in the same batch. A move out of Pribadi can only be taken back as long as the rules for going into it hold. A relation that was dropped because of the move is no loss on the screen of whoever took it back: the application keeps it aside while the two may not meet (`may_meet`), so after the undo it finds it missing in the view and sends `Relate`.

| Race | Why it is right |
| --- | --- |
| Rani moves, Dewi renames | both happen. A command names the task, not the project |
| Rani moves, Dewi sets a status of the old project | Rani first: that stage is none of the new project: `unavailable`. Dewi first: it moves with that status |
| Rani takes a task into Pribadi, Dewi comments on it | Dewi first: the move is refused, somebody else has to do with it. Rani first: the comment is `unavailable`, as for a task that was never there |
| two move it to different projects | the second one names a `from` that is no longer right: nothing. The screen shows where it is |
| the move of a whole against a new part | first the part: it goes along. First the move: the `CreateTask` names the old project, and its whole is not there: `unavailable`, title kept |

## 39. Repeating, exactly once

Only the server makes the next task. The application never guesses it: it shows the task as finished, and the next one comes with the delivery. `make_next` and `take_next_back` in the domain stay off for a server workspace.

`Repeat` on the wire is `Repeat` in the domain, and `next_after` there is the one rule for days. The server calls it, so both count alike. "Today" is the day of `now` with `utc_offset_minutes` of the workspace. `ChangeTask` with `Repeat`: work in P, `is_possible` (else `invalid`); on a done task only `None`, else `unavailable`.

**A living task gets a stage of the kind done** that had another kind, by `ChangeTask`, `DeleteStage`, or `RestoreStage`, and `repeat` is set:
1. Take `repeat` off it.
2. `old` = the day it is due, or today. `day` = `next_after(old)`, again while it is before today. `later` = `day` - `old`.
3. Make a duplicate (section 41) with all living parts, also finished ones. IDs of tasks and steps from the mint of the server. Creator: R. Origin: `Repeated { after }`. Stage: the first one for new work. It stands behind the finished one. All days, also of steps, move by `later`; without a due day it is due on `day`.
4. The next one gets the `repeat`.
5. A row in `follow_ups (finished, next, parts, repeat)`.
6. Events: all new tasks, and the finished one, whose `next` is new.

A finished task gets nothing in its history for the `repeat` that it hands on. A day beyond `Day::LAST` becomes that one. Whoever is not active any more gives way: R is the owner, and helpers and owners of steps are left out. So are tags, fields, and options that mean nothing. As a part of a whole the next one is one too, even above `PARTS`, because nobody could finish the task otherwise. If the status for new work is the one that `DeleteStage` is about to delete, the next living one counts.

**It gets a stage of another kind** and has a row in `follow_ups` that is not over: if nobody worked on the next one or its parts, they are deleted (as `DeleteTask` does it), `is_over` is set, and the finished one gets `repeat` back. Otherwise everything stays, and the series goes on with the next one. Nobody worked on it: for each of the tasks that are still there, one entry in the history, no living comment, no relation, no living message about it, and no file but the untouched copies that came with it. The next one is in the same project.

**A deleted next one is restored** (row with `is_over`): if the finished one has another row that is not over, the restored one loses its `repeat`; else, if the finished one has a `repeat`, that is taken off and the row counts again. So a series goes on in one place.

`next` in the record is only there while that task is there and in the same project. If it moved into Pribadi, its ID would tell of it.

| Race | Why it is right |
| --- | --- |
| two finish it at once | the lock. The second one finds it done: the same kind, nothing follows. One row for a finished task that is not over (`one_follow_up_for_a_task`) says it again |
| the batch arrives twice | the row in `commands` (section 3) |
| finished offline, and a server had finished it before | `ChangeTask` to the same stage changes nothing; to another done stage only the stage |
| finished and opened again in one batch | the next one is made and deleted, and makes no event |
| Rani opens it again while Dewi writes a comment on the next one | Dewi first: it stays. Rani first: Dewi hears `unavailable`, and her words are kept |

## 40. History

Rows in `task_changes`, written only by the server, in the savepoint of the command that changes the task. It is **no record and has no events**: whatever writes an entry also changes the task, and that event tells the application to look again.

**What is written**: one entry `Created`, `Copied`, `Repeated`, or `FromTemplate` for each new task, and one for each change that has a kind in `Happened`. Nothing for the order, for deleting and restoring a task, for comments, and for files, as in the domain. Several entries of one command are written in the order: whole, project, stage, the rest.

**Names as they were.** A status, a tag, a field, an option, a step, and a template are written with their name of that moment, because they can be renamed or go. Another task is a pair (project, number); in the table also its ID, under `task`, which is never sent. A person is an ID. The description is only said to have changed. To see that somebody took it back within the five minutes, the entry has a digest of the text before under `was`, which is never sent.

**Five minutes.** Before writing, look at the last entry of the task. If it is by the same person, not older than `HISTORY_MERGE` minutes counted from its own time, and has the same `keeper_id`, do what `ChangeKind::then` in `history.rs` does: join them, or if everything is as before delete it. A joined entry has the number and the time of the new one, as in the domain. `last_change` only goes up, so a number is never used twice. `Whole` compares the tasks and not whether somebody sees them. `Tagged` and `Untagged` compare what the tags mean.

**For a reader** who sees the task:
1. Entries with a `keeper_id` other than R are left out. It is whose private project the task was in when it was written. The entry of moving out has none, so others see that it came from somewhere, not from where.
2. A `KeyIn` is left out if its project is not in `V(R)`.
3. A `Relation` is left out as a whole if the other task is in no project in `V(R)` **now**, or its key was in one that is not.
4. The count is counted after 1 and 3.

So the history of one task can be longer for one reader than for another, and nobody is told that something is missing. `finished_at` and `handoff` are in the record, because lists and charts need them for tasks that nobody opened. `handoff` is the last change of the owner, after joining: taking it back at once takes it off again.

**The overview** asks `Load::LatestChanges` when it is opened, and again at most every 5 s while deliveries bring tasks of that project: the 6 latest of all living tasks in it, by time, with the same rules. Everything else in it is counted from the tasks in the copy.

| Race | Why it is right |
| --- | --- |
| a page was read just before a change | the task comes with a delivery after it, and that asks again. A page with a lower `at` than the one shown is dropped |
| the last entry is joined between two pages | pages go on from a number downwards. The joined one has a higher number, and is on the first page, which is asked again |
| a task moves into Pribadi while its history is on the screen | `removed` takes the task and with it everything that was loaded for it. A page that arrives later is for a task that is not there, and is dropped |

## 41. Templates, copies, and several at once

**All or nothing.** `CreateTasks` has 1 to `TASKS_AT_ONCE` tasks, else `invalid`. Each one is checked and written as `CreateTask`, in order, so a later one can name an earlier one as `after` or `whole`. One refusal refuses the batch. The application puts it into a batch of its own with what belongs to it. It is never cut into several: if it is larger than `BATCH_BYTES`, the application says that this is too much at once and makes nothing.

**A duplicate** is made by the application, from what it has: title, description, priority, owner, dates, living tags and what they mean, values, files, steps without their ticks, helpers and step owners who are still active; the first stage for new work; `origin` = `Task`. No comments, relations, history, or repeat. It stands behind the original, and is a part of the same whole. With parts: the same for each. The files are taken over by ID: each one must be on a living task in `V(R)`, itself, and not removed there, and becomes a row with `is_copy`, added by R. A file that was removed meanwhile refuses the batch.

**Templates**

| Command | Needs | Does | Events |
| --- | --- | --- | --- |
| `SaveTemplate` | set up in P, the ID is free, name not blank and at most `TEMPLATE_NAME`, 1 to `TASKS_AT_ONCE` plans, each text within its own limit and all of them within `TEMPLATE_TEXTS`, `whole` names an earlier plan that has none. `taken`, `full`: `TEMPLATES` | the row. In a shared project, private tags are left out of it | template |
| `RenameTemplate` | set up in P, not deleted. `taken` | the name | template |
| `DeleteTemplate`, `RestoreTemplate` | set up in P; at most 30 days. A name that is taken becomes "name 2" | `deleted_at` | template |

A template never changes otherwise. The people, fields, and options in it are not looked up: they are IDs that mean nothing where they do not belong. Its texts are cleaned as those of tasks, days are at most `Day::LAST`, and a start is not after the day it is due.

**`origin`.** `Copied` names the other task if it is there and in `V(R)`. `FromTemplate` has the name of a living template **of the project the task is made in**; one of another project is `Created`, because its name could tell of a project that others do not see. What it names can be gone when it is used: the application leaves out people who are not active, tags that mean nothing, and values of fields or options that are not there; the owner is then R. Using it is `CreateTasks`, all wholes one after the other and then the parts behind their wholes, with `origin` = `Template`. The server does not compare the tasks with the plans.

| Race | Why it is right |
| --- | --- |
| a field is deleted while a template is used | the batch is refused as a whole. Trying again leaves the field out |
| the template is deleted before the batch arrives | the tasks are made, as `Created` |
| undo of several tasks | one batch of `DeleteTask`, above `BATCH_COMMANDS` several. Each one is deleted only once, so repeating is harmless |

## 42. Links between chat and tasks

A message is about at most one task: `messages.task_id`. In the domain several claims stand behind each other and the newest living one counts. A server keeps only the last one.

| Command | Needs | Does | Events |
| --- | --- | --- | --- |
| `LinkMessage` with a task | write in C, the message is there, no line, and shares no task. The task is there and shared, work in its P | the link | message |
| `LinkMessage` without | write in C, the message is there and shares no task | no link | message |
| `SendMessage` with `shares` | what it needs without; the task is there, shared, and in `V(R)`, also in an archived project | the message with the link, `shares_task`, and the key and title of now | as before |

- `only_if` of `LinkMessage` compares with the task that is there now: a deleted one counts as none, and its own ID fits as well, because the record still has it. A task that R does not see is not none, so it is not overwritten.
- "Make a task of this message" is `CreateTask` and `LinkMessage` with `only_if` = none. If somebody was faster, the second task is made and the message stays with the first. Without `only_if` the batch would take the message away from it.
- `DeleteMessage` and `DeleteTask` leave the link in the table, so both can come back. Passing on a message that shares a task shares it again, if whoever passes it on sees the task; otherwise only its words and files go on, and without any it is `unavailable`. `shares` in the same command wins over that. A link that was made by hand is not passed on.
- A private task is never linked, shared, or passed on: `unavailable`, and a trigger looks again.

**What a reader gets** (`named_in`, `for_reader`): `Message.task` only if its project is in `V(R)`. Without it, nothing of the ID, the project, the key, or the title is in the message. `shares_task` stays, because the message may have no words, and the application says "a task that you cannot see". With it, the card shows the task of the copy, and if that is deleted, `was`. A plain link to a deleted task shows nothing.

A task that comes into sight later, because R gained its project: a message that is held stays without the link until it changes or is loaded again (section 12), as with quotes. If R loses the project, the application takes the link and `was` out of every message it holds, in the same step.

**Messages about a task** (`Load::Talk`): living messages with this task in conversations in `V(R)`, by (`sent_at`, `id`) downwards, `TALK_PAGE` for a page, with the count. Their records come along and stay as pieces while the panel is open (section 20). The panel asks when it is opened, and again when a delivery brings a message with a link to this task, or takes one away.
**Tasks of a channel** (`Load::TasksIn`): the different living tasks in `V(R)` that living messages in it are about. For the tab "Tasks" of a channel, the same way. Everything else about them is in the copy.

Words in a card are not looked through by the search for messages: the text would find what the reader may not see. The task itself is found among the tasks.

| Race | Why it is right |
| --- | --- |
| two make a task from one message | `only_if`: two tasks, one link, nothing lost |
| the task goes into Pribadi while someone links a message to it | linked first: the move is refused. Moved first: `unavailable` |
| undo of a link after somebody made another one | `only_if` = the one that was set: nothing |

## 43. What is loaded later

Measured in PostgreSQL 18 on a laptop with 5,000 tasks, each with 3 steps, 2 tags, a helper, a value, 6 comments, and 12 entries of history, as the JSON of the records:

| Part | Size | Reading it |
| --- | --- | --- |
| tasks as in step 3 | 2.3 MB | 7 ms |
| their details | 1.5 MB | 21 ms in five queries |
| 30,000 comments | 7.1 MB | 29 ms |
| 60,000 entries of history | 10.7 MB | not measured as a whole |
| one task: comments, or history | up to 50 of each | below 1 ms |

Through the whole server, a debug build, once with 5,000 tasks as in step 3 and once with 3 steps, 2 tags, a helper, 6 comments, and 12 entries of history on each (`tests/task_load.rs`):

| | Step 3 | Step 4 |
| --- | --- | --- |
| a snapshot | 1.8 MB, 78 ms | 2.6 MB, 219 ms, for the details |
| memory of the server and the test after it | 38 MB | 46 MB |
| one change of a task, sent and heard | 13 ms | 19 ms |
| one comment, sent and heard | | 20 ms |
| a task that repeats is finished | | 28 ms |
| a page of comments, of history, or the latest changes | | 6 to 8 ms |
| looking through 30,000 comments | | 7 to 11 ms |

So **details come with the task**, and with them everything that lists, boards, filters, and charts look at. **Comments and history come when a task is opened.** They would make a snapshot more than five times as large, for texts that hardly anyone opens again. The number of comments is in the record.

**Comments in the application.** `held: Option<Position>` for each task that is open, and the comments from there to the end. Rules, all tested:
1. Without `held` the base has no comment of the task, except pieces that something on the screen asked for.
2. With `held = p`, the base has **every** living comment with a position from `p` on, as of the cursor. `p` = 1: all.
3. `Load::Comments` without `before` gives the last `PAGE` living ones and a stretch from the first of them, or from 1 if there are no more. With `before` the `PAGE` before it, and a stretch that ends right before it: `from` is only moved down if `before` is the present `held`. Otherwise the page is dropped.
4. A page belongs to its `at`. It is only used if that is the cursor, exactly as in section 20: the server answers after the delivery of the same pass.
5. A comment in a delivery is kept if its position is at least `held`, else dropped. `removed` takes it out. A comment that comes back below `held` is dropped too, and is there when the page before is loaded.
6. The task goes, or its project is lost: `held` and all its comments go. The task moves within sight: the comments stay.
7. When nobody looks at the task, they go too, but for the last 20 tasks. A snapshot clears all of it, and what is open asks again.
8. The count that is shown is `details.comments` of the view: the base, plus and minus what is in the queue. Never the length of the list.

Own comments that wait stand at the end without a position, like messages. `file.rs` keeps none of the loaded comments, only those in the queue.

**History in the application** is never in the base. A page belongs to the open panel, and is asked again as section 40 says. Without a connection it says that it cannot be loaded now. The number in its title is `count` of the first page.

`Page` for each request:

| `Load` | `records` | besides |
| --- | --- | --- |
| `Comments` | comments, by position | `comments` = the stretch |
| `CommentPieces` | those that are there and in sight. Asking for more than `PIECES` gives none | |
| `History` | | `changes`, at most `HISTORY_PAGE`, `count` on the first page |
| `LatestChanges` | | `changes` |
| `Talk` | the messages and the heads of their threads | `messages`, `count` on the first page |
| `TasksIn` | | `tasks`, at most `TASKS_IN` |

A page with fewer than its most is the last one. What is out of sight, deleted, or not there is an empty page: for `Comments` without a stretch. They count as loads in section 27.

| Race | Why it is right |
| --- | --- |
| a comment arrives while its page is on the way | the page is at the cursor, so it has the comment, or the next delivery brings it |
| a comment is deleted between two pages | pages go on from a position. The page after it has one fewer, and none twice |
| sight of the project is lost while a page is on the way | the `lost` comes first, and then an empty page |

## 44. Looking for comments and their files

`POST .../search/comments` with `CommentSearch`, `.../search/comment-files` with `CommentFileSearch`. New paths instead of new fields, so that an application of step 3 never gets an answer that it cannot read. Everything of section 26 holds: rights first, folding, words, limits, `statement_timeout`, plans, no logs, counting up to 1,000, results never in the base.

- Comments that are not deleted, on living tasks in `V(R)`, also in archived projects. `comments.searched` has the words and the names of the files. The order is `sent_at`, then `id`.
- Files that are not removed, in such comments. A word is in the name of the file or of whoever added it.
- Tasks, their old keys, and the files of tasks themselves are looked for in the copy, which is whole. The application joins its own hits with those of the server by time. The page "Files" adds both sources to those of section 26.

## 45. Removed for good

`src/tasks/forget.rs` is the step for tasks and comments, `Events::store` writes its events, and the readers are woken once the workspace is done. The files are in `files/cleaning.rs`.

30 days after it was deleted, a thing can no longer be restored, whether it is gone yet or not. `src/cleaning.rs` removes it once an hour, in steps of 500 under the lock, as in section 24. A step that takes something out of a record that people hold is a change like any other: a `seq`, and events for those records.

| Thing | What goes | Records that change |
| --- | --- | --- |
| task | first `whole_id` of its parts, and in messages the link, `shared_key`, `shared_title`; then the row with everything that hangs on it | living parts, living related tasks, living messages. Not the finished one before it: its `next` went when the task was deleted |
| step, file of a task or comment | the row | none |
| comment | the row with its files and reactions. Its answers no longer name it | living answers |
| field | the row, its options, and all values | none: neither is in a record |
| template | the row | none |

Names stay for good: statuses, options, tags, and the numbers of a removed task (`last_number` only goes up). They are small, and tasks or other names point to them. A file whose last use went is cleaned a day later as in section 24.

| Race | Why it is right |
| --- | --- |
| restored in the moment it is removed | the lock. Restored first: `deleted_at` is empty and the step passes it over. After: `unavailable`, as after 30 days in any case |

## 46. From the domain to the wire: tasks

As section 29. Everything that a workspace without a server does stays as it is.

| Feature | Domain now | On the wire | What has to change |
| --- | --- | --- | --- |
| projects | `create_project`, `rename_project`, `set_project_archived`, `is_last_project`, `check_project_name`, `check_prefix`, `suggest_prefix`; `Project { keeper }` | `CreateProject`, `ChangeProject`; `is_private` | `suggest_prefix` leaves out the prefix of the private project, as it does today. `keeper` = me if `is_private` |
| statuses | `add_stage`, `rename_stage`, `recolor_stage`, `move_stage`, `delete_stage`, `undo_stage`; `Stage { fate }`, `stage_ends` | `AddStage`, `ChangeStage`, `PlaceStage`, `DeleteStage`, `RestoreStage`; only living ones, in `Project.stages` | a deleted one stays in `setup.stages` with its `fate`, so that undo and history find its name. The tasks of the deleted one change in the view too: the diff compares after `DeleteStage` was applied, and sends no `ChangeTask` for them |
| fields | `add_field`, `rename_field`, `show_field`, `delete_field`, `add_option`, `rename_option`, `delete_option`, `undo_field`; `set_task_field`, `field_value`; `Task.fields` | `AddField` .. `RestoreOption`; `TaskField::Value`; `TaskDetails.values` | a value of a field that is not living is not compared |
| tags | `tag`, `set_tagged`, `set_first_tag`, `set_tags`, `rename_tag`, `recolor_tag`, `delete_tag`, `merge_tags`, `undo_tag_change`; `Tag { color, fate }`, `Task.tags` | `CreateTag` .. `RestoreTag`, `TagTask`; `Tag`, `TaskDetails.tags` | `Task.tags` keeps the IDs as they are in the record. The diff compares lists of IDs: one `TagTask` for each that came or went, and with `before` for the fewest that explain another order. `private_in` if the tag is only on private tasks of the screen |
| helpers | `set_helper` and its undo; `Task.helpers` | `SetHelper`; `TaskDetails.helpers` | compared as a set |
| steps | `add_step`, `rename_step`, `toggle_step`, `set_step_owner`, `set_step_due`, `delete_step`, `restore_step`, `move_step`, `nudge_step`, `arrange_steps` | `AddStep`, `ChangeStep`, `PlaceStep`, `DeleteStep`, `RestoreStep`; `TaskDetails.steps` | IDs from the mint instead of `next_entry`. Order as for tasks: all but a longest increasing run |
| comments | `answer_comment_with`, `edit_comment`, `delete_comment`, `restore_comment`, `react_comment_by`; `Task.comments` | `AddComment` .. `ReactToComment`; `Comment`, `CommentStretch` | `Task.comment_window: Option<{ from, count, is_loading }>` which no local workspace has. Whatever counts with `comments.len()` takes the count. IDs from the mint, order by position |
| files | `attach_to_task`, `remove_file`, `restore_file`, `FilePlace::{Task, Comment}`; `Task.files` | `AddTaskFiles`, `RemoveTaskFile`, `RestoreTaskFile`; `TaskDetails.files` | `Upload` for a task. `files(scope)` reads tasks from the copy |
| parts | `create_subtask`, `set_parent`, `undo_stand_alone`, `subtasks`; `Task.parent` and `Task.subtasks` | `NewDetails.whole`, `TaskField::Whole`; `TaskDetails.whole` | `subtasks` is derived: tasks with this whole, by rank. `parent_log` and `stand_alone` are the server's work (section 37) |
| relations | `set_relation`, `undo_relation`, `bonds` | `Relate`; `TaskDetails.relations` | a bond is there if either side names the other. One that `may_meet` hides is not compared |
| repeating | `set_task_repeat`, `next_of`, `repeats`, `undo_repeat`; `follow_up` | `TaskField::Repeat`; `TaskDetails.{repeat, next}` | `write` sets `follow_up` from `next`. When `next` appears on a task that I finished, add a `NextTask` to `repeats`, so the person is told once. Undo of that is `ChangeTask` of the stage |
| moving | `move_to_project`, `undo_place`; `former: Vec<FormerKey>` | `MoveTask`; `TaskDetails.former` | the diff finds another `project`. One command for a whole: parts that went along are in the view after it was applied |
| duplicates, several | `duplicate_task`, `use_template`, `create_tasks` in the new form | `CreateTasks` | more than one new task from one action. A set `Task.made_with: Option<BatchKey>`, never stored, tells the diff what belongs together |
| templates | `save_task_as_template`, `save_project_as_template`, `rename_template`, `delete_template`, `undo_template`; `is_gone` | `SaveTemplate` .. `RestoreTemplate`; `Template` | |
| history | `Task.history`, `Change`, `ChangeKind`, `handoffs()` | `TaskChange`, `Happened`, `Load::History`; `handoff`, `finished_at` | on a server `Task.history` is what was loaded. `ChangeKind` needs names beside its IDs, keys that can be missing, a description without words, and "something changed". `task_panel/handoff.rs` and `views.rs` (`finished_day`) take the two fields of the record |
| overview | `overview`, 6 latest changes in `tasks/src/overview.rs` | `Load::LatestChanges` | the list comes from the page |
| links | `link_task`, `unlink_task`, `relink_task`, `undo_link`, `share_task`, `messages_about`, `tasks_of_channel`; `task_claims`, `Message.{task, shared}` | `LinkMessage`, `NewMessage.shares`; `Message.{task, shares_task}`, `Load::Talk`, `Load::TasksIn` | on a server a message has one claim at most. `messages_about` and the tab show the pages |
| search | `find_comments`, `find_shared_files` | `CommentSearch`, `CommentFileSearch` | section 44 |

**IDs.** All kinds of `protocol::ids` with "the application, with `IdMint`" come from the mint in a server workspace, also stages, and projects with `next_project`. The five standard stages follow from the project.

**Shared rules**, besides those of section 29, called by both sides: `Repeat::next_after`, `prefix_of`, `numbered_name`, `RelationKind::opposite`, `Repeat::is_possible`. A day of `next_after` is one of the application: `Day - Day::FIRST_IN_APP`, never below 0.

**Capabilities.** Their names on the wire are new: `project_setup`, `task_parts`, `task_changes`, `task_talk`, `comments`, `task_files`, `repeating`, `templates`. The application of step 3 has views behind `projects`, `task_details`, `task_history`, and `task_links`, but cannot send what someone does in them. It must never see those words, and must go on hiding the views.
The views look at `TaskDetails` for everything today. They have to ask for `Comments`, `TaskFiles`, `Repeating`, and `Templates` one by one, among them `search/src/view.rs`, `tasks/src/menus.rs`, and `app/src/task_panel/`. With files of a task, `Files` is needed as well.

**An older application on this server** works as before. It skips the new kinds and fields, and sees a message that only shares a task as an empty one. **This application on an older server** gets no new capability and shows nothing new. The new epoch in `0004` makes every copy load again once, and `RECORDS` 3 does the same for the new application. The queue stays in both, and what was accepted before is sent again and recognised by its ID.

**Still hidden:** the inbox and its badge, reasons for notices, reminders, scheduled messages, teams, documents, calls, meetings, goals, approvals, automation, apps, the office. Saved views, stars, drafts, and muting stay on the device.

## 47. Who builds what in step 4

As section 30: two parts on each side, the second after the first, and the two sides at the same time. The types, the migration, and this document are finished, and so are both parts of the server.

| Part | Builds | Announces |
| --- | --- | --- |
| server A | sections 31 to 35, 37, 38; helpers and steps of 36; `CreateTasks`; writing the history (40) for everything it changes; `NewDetails` but `files`, `repeat`, and `origin` | `Projects`, `TaskDetails` |
| server B | comments and files of 36; 39; reading the history of 40; 41 with `files`, `repeat`, and `origin` in `NewDetails`; 42 to 45 | `Comments`, `TaskFiles`, `Repeating`, `Templates`, `TaskHistory`, `TaskLinks`, which makes it `STEP_4` |
| app A | the diff, view, and write of section 7 for the same as server A, with their views, undo, and `tag_aliases`; the capabilities one by one; the four faults below | |
| app B | the same as server B: comment windows, pages of history, cards, templates, search, uploads for tasks | |

### Server: seams

| File | A | B |
| --- | --- | --- |
| `src/workspaces/change.rs` | `run` passes everything about tasks on to `tasks::run(change, &Command)` and `projects::run`, or it grows above the limit of lines. `replaced_tags`, `meant_tag`. After the last command `SET CONSTRAINTS ALL IMMEDIATE`, so that a trigger that was needed shows up as a bug and not at the commit | adds arms in `tasks::run`, before `other => projects::run`, and for templates in `projects::run`, whose `_` is `unsupported` |
| `src/projects/{mod,stages,fields,tags,records}.rs` | new | `templates.rs`, and `records.rs` for them |
| `src/tasks/details.rs` | new: `of_tasks(conn, workspace, &[i64]) -> HashMap<i64, TaskDetails>`, one query for each table, never one for each task. `former`, `relations` are whole there, and cut in `for_reader` | `files`, `next`. `comments`, `finished_at`, `repeat`, and `handoff` are columns of `TaskRow`, which A reads |
| `src/tasks/{steps,helpers,parts,relations,moving,tags,values}.rs` | new. `lists.rs`: the one order of fields, steps, and the tags of a task | |
| `src/tasks/create.rs` | `create(change, &NewTask)`, used by `CreateTask`, `CreateTasks`. Refuses `files` and `repeat` as `unsupported` in `clean`, and takes `origin` as none: the entry is always `Created` | removes that, also `TaskField::Repeat` in `commands.rs`. Adds the files and the origin. The next task of a series is written by `repeating.rs` in a few statements for all of its parts, not by `create` |
| `src/tasks/stage.rs` | `set_stage(change, &[TaskRow], StageId, leaving)` is the **only** place that changes a stage inside a project: `ChangeTask`, `DeleteStage`, `RestoreStage`. The rows hold the stage before. It writes the history. `MoveTask` never changes whether a task is done, so it does not call it | calls `repeating::follow` at its end, `repeating::settle` in `commands::restore`, and `note_finished` wherever a next task goes, comes back, or moves |
| `src/tasks/history.rs` | `note(change, task, Happened)`, and `note_all` with at most one entry for each task. `KeyIn` of the server, the five minutes, `keeper_id`. A row has `task` and `was` beside what `Happened` has | `src/tasks/changes.rs`: reading for a reader, the count, the latest ones |
| `src/tasks/moving.rs` | `can_be_private` with all its conditions. The tables for comments, files, and messages are there, and empty | |
| `src/tasks/{comments,files,repeating}.rs`, `src/chat/{links,about}.rs` | | new |
| `src/chat/{messages,records}.rs`, `src/files/{cleaning,downloads,uploads}.rs` | | `shares`, links, the right to download, `IS_USED`, `FilePurpose::Task` in `uploads.rs` |
| `src/sync/news.rs` | `Tag` in the workspace scope and in the private project; `named_in` and `for_reader` for `Record::Task` (`former`, `relations`) | `Template` in the project scope; `Comment` by itself only, never with a scope; `Message.task` in both functions |
| `src/sync/events.rs` | done | |
| `src/sync/mod.rs` | `CAPABILITIES` is the front of `Capability::STEP_4` | made it all of it |
| `src/sync/loads.rs` | | the six new loads |
| `src/search/`, `src/cleaning.rs`, `src/tasks/forget.rs` | | sections 44 and 45. A step with events uses `Events::store` |
| `src/workspaces/{founding,joining}.rs`, `src/dev_seed.rs` | the private project of everyone. A database of step 2 in `tests/keeping.rs` | |
| `migrations/` | `0004` is there for both, and may be corrected as long as it ran nowhere but in tests. Afterwards `0005` | |

`tests/task_schema.rs` holds what the database refuses. Each trigger there is a net below a check in the code, never the check itself: what it stops is a 500, and the application would try again for ever.

### Application: seams

| File | A | B |
| --- | --- | --- |
| `domain/src/sync/base.rs` | `tags`, `put`, `remove`, `lose` (a private project takes its tags along) | `templates`, `comments` with `held`. Its rules in a new `comments.rs` |
| `domain/src/sync/view.rs` | becomes `view.rs` and `view_tasks.rs`: every command of A | the commands of B |
| `domain/src/sync/{diff,write}.rs` | `diff_tasks.rs`, `diff_projects.rs`, `write_tasks.rs` | `diff_comments.rs`, the fields for files, `repeat`, `next`, and links |
| `domain/src/sync/convert.rs` | a new `convert_tasks.rs`, with the new IDs in `from_wire!` and `on_wire!` | `Happened`, comments, templates |
| `domain/src/sync/{queue,asks}.rs` | what depends on a refused batch: projects, stages, fields, options, tags, steps, wholes. `renamed` for tags | comments, templates, and uploads for tasks |
| `domain/src/sync/bin.rs` | tasks with all details, steps, stages, fields, tags | comments, files, templates |
| `domain/src/sync/file.rs` | `tag_aliases`, with `#[serde(default)]` | |
| `domain/src/sync/tests/server/` | the model server for the commands of A, from this document alone | for those of B, with the loads |
| `domain` | `Project.keeper`; `Task.former`, `Task.subtasks` as section 46 says | `Task.comment_window`, `ChangeKind`, `Message` |
| `app/src/remote/` | | `find.rs` for section 44, `talk.rs` for the loads, `uploads.rs` for `FilePurpose::Task` |
| views | `tasks/`, `app/src/task_panel/` but those of B, `chat/src/host.rs` as far as capabilities go | `task_panel/{comments,files,history,talk,handoff,repeat}.rs`, `tasks/src/overview.rs`, the tab "Tasks", cards in messages, templates in `tasks/src/project_setup/`, `search/src/view.rs` |
| `locales/` | texts for a refusal of each new thing, in both languages | the same, and "a task that you cannot see" |

**For app A, left from step 3:**
1. A reply that is delivered before the answer to its own command, in a thread that is not held, counts twice in `reply_count` until the answer. The view must not add a queued reply whose ID the root or the base knows, or that the delivery of its `seq` has passed.
2. Two windows with the same conversation and different words in the find bar or the list of files share one `Finder`, and show each other's results. The key of a `Finder` needs the window.
3. Deleting a message whose files still go up lets the upload end first. The entry has never left the device, so both go: the batch, and the upload.
4. A file that was taken out of a message which the window does not hold stays in the cache until the next `prune`.

Tests that both sides owe each other, as in section 30: the model server, the small application in `backend/tests/common/`, and a script with real applications after `scripts/two_apps.py`. The tables of races above are the list of tests: one for each line.
