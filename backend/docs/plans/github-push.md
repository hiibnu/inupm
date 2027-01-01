# Plan: GitHub pushes in a channel

Status: approved on 2027-01-01 and built on 2027-01-02, with all decisions as they stand here. What counts from now on is `docs/ARCHITECTURE.md`, sections 107 to 110. Still open: a real repository against the VPS, once, by hand.

Different from what stands below:

- Automation and the audit came first, so it is `0012_github.sql`, `STEP_11`, and `RECORDS` 11.
- The address ends with a key, so that strangers who count through the numbers take no places.
- Places for bodies are 2 for each workspace and 8 for all, and a body has 8 seconds. With 4 for all, one slow sender could have held up everybody.
- A repeated delivery is known by the hash of its body, not by its signature, so it also counts once after the secret was renewed.
- Connecting, renewing, and removing are entries of the audit.

## What it does

An owner or admin connects a GitHub repository to one channel. From then on, each push shows as one quiet line in that channel:

```text
⎇  sari-dev mengirim 3 commit ke main di studioalva-dev/gudang   14.20
   a1b2c3d  Perbaiki cetak struk                  [Buka di GitHub]
```

**Why:** the team sees in the conversation that code moved, without opening GitHub and without anyone reporting it.

**Done when:** a push to a real repository shows in the channel of two people within a few seconds, a forged or repeated request shows nothing, and an older application on the same server works as before.

## Before this starts

Goals on the server (step 9) are being built and are not committed: `0010_goals.sql`, `STEP_9`, and `RECORDS` 9. This plan comes after them and takes `0011`, `STEP_10`, and `RECORDS` 10. Both change `frames.rs`, `lib.rs`, `limits.rs`, `ids.rs`, and `convert.rs` of the same crates, so they must not be built at the same time.

## Approaches

| | How | Trade-off |
| --- | --- | --- |
| **A. A line of the conversation (chosen)** | A new `ChatLine::Push`, written by the server like the line of a meeting | Small. Words of a commit can never call anyone, and older applications skip it. No unread mark, no search, no replies |
| B. A message by an app | Authors that are no members, on the wire and in the database | A push could be answered, pinned, and found. But `messages.author_id` must be a member, so unread counts, inbox, search, quotes, and threads all change. An older application would show the words as those of a person |
| C. A GitHub App with OAuth | People sign in at GitHub and choose repositories | Nothing to copy by hand. Needs a registered app, tokens to keep, and a way back from the browser. Worth it only when inupm also has to read from GitHub |

B is the way to go once rules or other apps have to speak on a server. A does not stand in its way.

## Decisions

1. A push is quiet: it is not unread, makes no inbox item and no notice, and search does not find it. All lines work like that.
2. Nobody can delete a line, so a push cannot be deleted either. PRD 6.20 promises this for what an app said. It stays open for approach B, and the PRD says so.
3. One connection leads to one channel, and not to a project. Two channels need two webhooks.
4. A connection goes on when the person who made it leaves or is no admin any more. The invitation link ends in that case, but a connection that stops without a word would surprise the team. Somebody who still knows the secret could at worst write a false line. "Ganti secret" ends that.
5. Only owners and admins see the page on a server, as with invitations. In a local workspace it stays as it is, with its examples.
6. GitHub names are shown as they are and not linked to members. There are no numbers per person: PRD 6.11 rules out an activity history.

**Not in this plan:** pull requests, issues, and reviews; GitHub Enterprise on another address; a link between commits and tasks such as `PG-214`; other services and the general webhook; automation.

## The page

Without a connection:

```text
Aplikasi
Terpasang
  Belum ada aplikasi yang terpasang.
Bisa dipasang
  [⎇ GitHub   Kabar saat ada push ke repositori]
```

After choosing a channel, and later from the menu of the row:

```text
Sambungkan GitHub ke #gudang
  Di GitHub, buka repositori > Settings > Webhooks > Add webhook.
  Payload URL    https://…/v1/hooks/github/12/3        [Salin]
  Content type   application/json
  Secret         ••••••••••••             [Lihat]      [Salin]
  Event          Just the push event
  ○ Menunggu kabar pertama dari GitHub…
```

With a connection:

```text
⎇  studioalva-dev/gudang                                      [⋯]
   Ke #gudang · kabar terakhir 14.20
   ⋯  Petunjuk sambungan / Ganti secret… / Lepas…
```

- The page asks again every 30 seconds while it is shown, as the list of invitations does. So "Menunggu…" turns into the name of the repository by itself.
- "Ganti secret" and "Lepas" ask first, because neither can be undone.
- "Kirim contoh" does not exist on a server, where nothing is made up.

## The server

### What is stored (`0011_github.sql`)

| Table | Holds |
| --- | --- |
| `github_hooks` | Workspace, ID, channel, who made it and when, a nonce of 32 bytes, the repository and the time of the last signed request (both empty at first) |
| `github_pushes` | The signature of each push that was written, for 30 days. Its key is workspace, hook, and signature |

- The secret is not stored. It is a keyed hash of the nonce (`Keys::mac`), as with the invitation link, so managers can see it again while a stolen backup forges nothing.
- Removing a connection deletes its row. The lines stay, because each holds all it shows.
- At most 20 connections in a workspace.

### Requests of managers

`GET` and `POST /v1/workspaces/{workspace}/hooks`, then `POST …/{id}/renew` and `POST …/{id}/remove`. Each answers with the whole list, as invitations do. Like those, they take the lock and make no event.

- Whoever connects must be in the channel, and it must not be archived.
- For a channel that the manager does not see, the answer names neither the channel nor the repository and holds no secret. Such a connection can still be removed.
- The wire type with the secret has no `Debug`, and the application never writes it to the disk.

### The request of GitHub

`POST /v1/hooks/github/{workspace}/{hook}`, without a session and without the protocol header. Caddy lets it through as it is, and no new setting is needed.

| Step | Rule | Otherwise |
| --- | --- | --- |
| 1 | The connection exists. Looked up before the body is read, so that strangers cannot fill the memory | 404 |
| 2 | One of 4 places for reading bodies is free | 503 |
| 3 | The body is at most 5 MiB | 413 |
| 4 | `X-Hub-Signature-256` fits the raw body, compared in constant time | 404, the same as in step 1 |
| 5 | The type is `application/json` | 415 |
| 6 | `X-GitHub-Event` is `push`. A `ping` only notes the time and the repository, if it names one. Everything else is ignored | 204 |
| 7 | A branch (`refs/heads/`), not deleted, with at least one commit | 204 |
| 8 | The connection has pushes left: 30 at once, then one every 6 seconds | 429 |
| 9 | The workspace is free within 8 seconds | 503 |
| 10 | Under the lock: the connection still exists, the channel is not archived, and this signature is new | 404, or 204 for a known one |

Then the line, the signature, and the time are stored in one transaction. The sender is woken and GitHub gets 204.

- GitHub waits 10 seconds and never tries again by itself. So step 9 must be shorter than that, and a push during an outage is lost until someone sends it again from "Recent deliveries". The guide says so.
- A repeated delivery has the same body and therefore the same signature. Unlike `X-GitHub-Delivery`, the signature cannot be changed by whoever repeats it.
- The change runs in `App::finish`, so it ends even if GitHub hangs up.
- Logs hold IDs and outcomes. Never a repository, a name, or a message.

### The line

`ChatLine::Push` holds the repository, the branch, the number of commits, the full hash of the last commit, the first line of its message, and the GitHub name of whoever pushed.

- All of it comes from outside, even though it is signed: anyone who may push chooses these words. Control characters and marks that change the direction of text are removed. Lengths: message 200, branch 255, name 100.
- A repository must look like `owner/name`, and a hash like 40 or 64 hex digits. Otherwise the request counts as malformed.
- The words are shown as plain text, without formats and mentions.
- The application makes the address `https://github.com/{repository}/commit/{hash}` itself and never opens one that came with a push.
- `messages.author_id` is whoever made the connection, because it needs a member. The line never shows that person.

## Steps

Every step leaves all checks green. Nothing shows in the application before the last one.

### 1. Protocol

- `protocol/src/github.rs`: `GithubHook`, `GithubHooks`, `NewGithubHook`, and the paths. `HookId` in `ids.rs`, the lengths in `limits.rs`.
- `ChatLine::Push` in `messages.rs`, `RECORDS` 10.
- `Capability::Apps` gets the wire name `connected_apps`. Older applications know `apps` and have only the simulation behind it. This is what goals, approvals, and documents did.
- `domain`: the line in `chat_changes.rs` and `sync/convert.rs`, and its words and icon in `chat/src/event_line.rs`. This belongs here, because the matches are exhaustive and nothing compiles otherwise.

Tests: each type there and back, an unknown line is skipped, the line is drawn and read out in both languages.

### 2. Connections on the server

- `0011_github.sql`, `src/github/mod.rs`, `src/github/hooks.rs`, `src/api/github.rs`.
- To reuse: `Inviter`, `link_token` and `is_open_to` of `invitations.rs` as the pattern, `visible`.

Tests: members and guests get 404; a channel the manager is not in is refused; a hidden channel is not named; the 21st connection is refused; another `INUPM_SECRET` gives another secret; renewing ends the old one.

### 3. Receiving

- `src/github/receiving.rs` (the ten steps) and `src/github/push.rs` (reading the payload, no I/O).
- To reuse: `Alone` of `change.rs` for a change without a batch, `chat::free_id` and `chat::tell_as` for the line, `Buckets`, `Shares`, `App::turn`, `App::finish`.
- `cleaning.rs`: signatures older than 30 days.

Tests: the example of GitHub for its signature (`It's a Secret to Everybody`, `Hello, World!`); a wrong signature, another body, and no signature; the same body twice at the same time gives one line; tags, deleted branches, and no commits; an archived channel; a body that is too large; a flood; a connection that is removed while a push waits for the lock; only readers of a private channel get the line; hostile names and messages; nothing of a payload in the logs.

### 4. The page

- `app/src/remote/hooks.rs`, after `remote/invites.rs`.
- `app/src/apps/server.rs`, after `members/requests.rs`: the list, the guide, renewing, removing. `AppsView` shows it on a server, and its examples otherwise. It never calls `add_app` there.
- `shell/session.rs`: on a server `Place::Apps` also needs `Permission::ConnectApps`.
- "Buka di GitHub" below the line, through `cx.open_url`.
- New words in `id.yml` and `en.yml`. Read `DESIGN.md` first.

Tests with `remote/tests/server.rs`: connect, wait, connected; each failure has its sentence; a member finds no way to the page, also not through Cmd+K or after a restart; the secret is in no file of the data folder.

### 5. Offer it

- `STEP_10` in `frames.rs` and `api.rs`.
- `ARCHITECTURE.md`: new sections after those about goals. `PRD.md` 6.20, `FEATURES.md`, `PANDUAN-UJI-COBA.md`, and both `AGENTS.md`. `backend/docs/GITHUB.md` is the guide for whoever connects a repository, like `GOOGLE.md`.
- `scripts/github.py`: two applications, one server, and signed requests as GitHub sends them, with a picture of each step.
- By hand, once: a real repository against the VPS. GitHub must reach the server over HTTPS, so this does not work with `localhost`.

Update the server first, then the applications. Either order is safe: without the capability the page stays hidden, and an older application skips the line.

## Checks

The commands under "Checks" in `backend/AGENTS.md` and `client-desktop/AGENTS.md`. Because the wire changes, also `two_apps.py` and `chat.py`, and because of the migration `deploy.py`.

## Risks

| Risk | Response |
| --- | --- |
| The form of GitHub starts with `application/x-www-form-urlencoded` | The guide names the type, and GitHub shows the 415 under "Recent deliveries" |
| A commit message holds a secret | It shows to everyone in the channel and cannot be deleted (decision 2). It is in the history of the repository as well |
| A busy repository floods a channel | 30 pushes at once, then one every 6 seconds. Removing the connection ends it |
| Whether a `ping` names the repository is not clear from the documentation | The name may be missing. The row then says "Tersambung" until the first push |

## Sources

Read on 2027-01-01 at docs.github.com: "Webhook events and payloads", "Validating webhook deliveries", "Best practices for using webhooks", "Handling failed webhook deliveries", "Creating webhooks". The fields of `push` and `ping` were only read as a summary. Compare them with a real delivery in step 3.
