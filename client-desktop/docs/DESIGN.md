# Design specification

Roomy, soft, and illustrated. White cards float on a pale gradient, people are drawn as characters, and the office is a place you want to look at.

## Rules

1. Reading order is content, person, state, controls.
2. Space comes first. When a screen feels full, remove something before making it smaller.
3. Depth has three steps only: raised, sheet, floating. Nothing else casts a shadow.
4. The accent, cobalt unless the user picks another scheme, means a link, focus, work in progress, or "you". Red means blocked, overdue, or a mention. Presence colours are only for people.
5. Pastel tiles tell objects apart. They never carry a state, and their colour is never the only difference.
6. One filled button per decision area.

**Not allowed:** glass blur, glow around interface elements, gradients on controls or text, emoji as icons, greeting heroes, KPI tiles, hover lift, staggered page loads, buttons that do nothing.

## Colour

Source of truth: `themes/inupm.json` for kit tokens and `crates/ui/src/tokens.rs` for app tokens. Views never contain raw colours. The drawings in `character.rs`, `reaction.rs`, and `art.rs`, and the building in `paint.rs`, carry their own colours because they are pictures. The mark of Google (`crates/ui/assets/google.svg`) has the colours that Google gives it.

- `crates/ui/src/scheme.rs` turns both into other colour schemes. A scheme has two seeds: the accent, and the hue of the frame and of all greys. It moves hue and saturation and keeps luminance, so contrast does not depend on the scheme. Red, amber, green, tiles, and presence never move.
- Where this document says cobalt, a view uses the accent from the theme.
- The frame gradient sits behind the sidebar and title bar only.
- Primary buttons are near-black in the light theme and near-white in the dark theme.
- Tests in `tokens.rs` check contrast: 4.5:1 for text on tints, 3:1 for presence.
- Portraits in the dark theme use mid-tone backgrounds, because dark hair disappears on dark ones.
- gpui-kit 1.1.0 clamps `list.active` and `table.active` to 20% alpha, so those use alpha values. Recheck at every upgrade.

## Type

Platform UI font. The theme base stays at 16 because it also drives spacing. Tabular figures for times, dates, counts, and keys.

| Style | Size / line |
|---|---|
| Title | 24 / 32 |
| Heading | 19 / 26 |
| Message | 15 / 24 |
| Row | 15 / 20 |
| Meta | 13 / 18 |
| Micro | 11 / 14, rail labels and counts only |

## Layout

| Region | Size |
|---|---|
| Window | 1440 × 900, minimum 960 × 640 |
| Title bar | 52 |
| Rail | 84 |
| Sidebar | 280 |
| Right panel | 416 (360 to 540), a card of its own |

Below 1240 the right panel covers the work card. Below 1080 the sidebar collapses. Two conversations are two sheets with the usual gap; then the limits are 1600 and 1200, and a side is never narrower than 280. Radius 10 for controls, 16 for cards, full for pills.

## Depth

| Step | For |
|---|---|
| Raised | Selected rows, task cards, the selected side of a switch |
| Sheet | The work card and the right panel |
| Floating | Composer, office controls, an overlaying panel |

## Components

**Portrait.** An original drawing of the person on a rounded square. The look belongs to the member, so chat, tasks, and the office show the same face. The person's name is always available as text or label. A photo of the person takes the place of the drawing, in the same shape and with a thin line around it, because it can have the colour of what is behind it. Until it is decoded only the tint shows. The office and a camera that is on keep the character.

**Photo dialog.** The picture in a large portrait shape, with nothing but the part that stays: no grid and no dark edges. Below it a slider for the size, then the one filled button. The square shrinks in a low window, so that the buttons stay in sight.

**Presence.** A badge on the corner of a portrait. The shape differs per state, so it works without colour: disc, disc with a bar, disc with two dots, thick ring, thin ring. Do not disturb replaces it with a moon. It appears in direct messages, profiles, and the office, never in message history.

**Status glyph.** One set for chat, list, board, and detail.

| Status | Shape | Colour |
|---|---|---|
| Not started | Hollow ring | Secondary text |
| In progress | Half-filled ring | Cobalt |
| In review | Ring with two bars | At risk |
| Blocked | Disc with a bar | Overdue |
| Done | Disc with a check | Done |

**Task card.** Raised, with the status glyph on a tinted tile, title, key, status, and owner. On the board, the key is followed by the key of the whole or the count of subtasks, and tags stand below the title.

**Task list.** One height for every row: glyph, key, title, then priority, steps, due date, and owner in fixed columns. Groups fold. Subtask marks and tags stand between title and priority. The limits grow with the text size: two tags from 860, one from 800, both 156 later in My tasks because of its project column, and below 680 a row drops tags, subtasks, steps, and project.

**Inbox.** Two lines per row: who did what where, then the message or task it is about. A cobalt dot and stronger text mean unread. News on the same object is one row that ends with the number of others; a date without a person carries a symbol tile instead of a face. The time gives way to the row's commands under the pointer or on the selected row.

**Sidebar row.** Tile or portrait, name, then the marks: muted, mentions, or a cobalt dot. Under the pointer a raised button takes the place of the marks and opens the menu. It is no Tab stop, because the row opens the same menu. The menu starts with the name of the conversation, since it can cover the row. A name that meets the button ends in an ellipsis.

**Sidebar group.** A quiet heading that folds the group, with at most one lasting button: a plus where something can be added, three dots where the group itself can be changed. The arrow shows under the pointer, and stays with the number of hidden rows while the group is folded. An own section without rows says so in one quiet line.

**Dragging in lists.** What moves shows its name on a small floating label below the pointer, so the goal stays in view. A 2 px accent line marks where it lands, or a pale accent fill if the whole group takes it. Nothing jumps before the drop.

**System line.** A change of the conversation: a small grey icon in the column of the portraits, then one quiet sentence and the time. No bubble, no portrait, no colour.

**Delivery.** One quiet line below your own message while it waits, red words only when it failed, with **Coba lagi** and **Hapus**. A sent message says nothing.

**Second side.** Both conversations look the same. The sidebar raises the row of the active one and gives the other a faint fill. A narrow header drops the faces first, then the words on the button that joins a call and the pin beside it, then the tile; tabs without room disappear whole.

**Window for one thing.** The same sheet without rail and sidebar. The title bar holds only the search, and the way back once there is one.

**Rail dot.** Red when a mention is unread, cobalt for other news.

**Quick switcher.** A dialog without a title: the field, then results under quiet headings. Places keep their tile or portrait, commands have a plain icon, so the two are easy to tell apart. The sidebar has a button that looks like the field; without the sidebar it is an icon in the title bar. It opens and closes without motion.

**Search page.** Messages, files, documents, comments, and goals are its sides, with counts. The field and four filters stand on one line and wrap where it is narrow, then rows. Messages have the height of the inbox: who, where, and the text around the first match. The selected row is what Enter opens while the keyboard stays in the field.

**Channel list.** The field and three choices on one line, then rows of one height: tile, name over purpose, member count, and either "Diikuti" in quiet text or an outlined **Gabung**. The only filled button makes a channel.

**Conversation tile.** A hash for an open channel, a lock for a private one, two people for a group. A direct chat shows the portrait instead. The same tile stands in the sidebar, the header, the switcher, and the details.

**Closed bar.** Takes the place of the composer where the member cannot write: one sentence with the reason, and one filled button that changes it. It is flat, because nothing can be typed there. The bar itself holds the keyboard, with an accent outline, so the first space of a sentence does not press the button.

**People picker.** Chosen people as chips above a field, then portrait, name, and quiet role, six rows before it scrolls. A check marks the chosen ones, a soft fill marks the row Enter takes. As an optional part of a form the list waits until someone types.

**Conversation details.** Tile, name, purpose, and kind in the middle, then the latest three pinned messages as outlined cards with a button for the rest, mute, archive and leave, and the members last because their number has no limit.

**Found words.** A yellow marker, the same in every scheme and nowhere else. The message someone was taken to has an outline in the focus colour, which does not move the text.

**Find bar.** Below the header of a conversation: the field with position and count inside it, older, newer, then the way to the threads. It appears without motion.

**Task title.** The title in the panel is its own field: plain text at rest, a soft fill under the pointer, an accent outline while it is edited. Its text lines up with everything below it in every state.

**Tag.** A small pill with its name on a pastel. The colour comes from the tag, says nothing about the task, and is never the only difference.

**Filters.** An icon with the current choice in words. On a narrow page an unused filter keeps only its icon; on the narrowest a chosen one does too, with a soft fill, and its tooltip holds the name. The search field never gets narrower than 112. Everything except owner and tag stands behind one "Filter" button, and those two join it when the page is narrow. Each choice is a chip on a line of its own, which exists only while something is chosen.

**Saved views.** One quiet button after the title. A changed view says "diubah" next to its name. Where the bar has no room, the button is an icon with a dot for the change, and the name takes the line below the title. Beside an open panel the layouts fold into one menu, so the name of the project stays whole.

**Project settings.** Statuses, fields, and templates on a segmented control in a dialog of one height. Rows unfold like those of the tag manager, one at a time, with the line for a new one below them. A status with a colour of its own keeps the glyph of its kind, so the colour is never the only difference.

**Fields of a project.** Rows of the panel like any other property, after the project. An empty one says so in muted words. Cards show the name before the value, the list only the value under a heading.

**Repeat mark.** Two grey arrows on rows, cards, and in the calendar. The sentence is in its label and in the panel.

**Tag picker.** A field above the list, open until someone leaves it, because tags often come in pairs. A check marks the tags of the task, a soft fill the row Enter takes, and the last row makes a tag from what was typed. With nothing typed, a quiet row below the list leads to the manager.

**Tag manager.** One row per tag: its pill, the number of tasks, a chevron. One row at a time unfolds on a soft fill, with the name, the six pastels, and two ghost buttons. The same rows stand on a settings page and in a dialog.

**Subtasks.** Status glyph, title, and a small portrait per row. A tree marks the count, a bent arrow the way to the whole; steps keep their own checklist icon.

**Helpers.** A stack of smaller portraits after the owner, without presence. In My tasks quiet words name the owner instead ("Membantu Lestari"), because every row there is yours.

**Related tasks.** Grouped under quiet headings in the order blocked by, blocks, related; rows like subtasks, with the key at the end. An hourglass with a key marks a waiting task on rows and cards. It stays grey, because red belongs to the status. A narrow row keeps only the hourglass, and its label holds the keys.

**Relation dialog.** Three kinds on a segmented control, then the list of the task picker. A refusal stands between them in one or two sentences, and goes away with the next choice.

**Steps and comments.** One quiet button per row holds everything that can be done with it, and appears like the controls of a message. A step turns into a one-line field in its place, a comment into the same raised field as a message. Afterwards the keyboard rests on the step, shown by an outline, or returns to the comment field. A due date and a portrait stand at the end of a step only when chosen. The grip appears in the margin under the pointer; a cobalt line shows where a dragged step will land, and the preview hangs below the pointer so it does not cover the line. A comment also offers its reaction and reply without the menu, and a reply starts with one muted line: arrow, name, words.

**History.** A heading with its count that unfolds ten entries, then all of them. Each is a sentence with a small portrait: who, what, when. No icons or colours per kind of change.

**Menus of a task.** A menu, month, or list of tags closes when what it belongs to scrolls, because it would no longer stand beside it.

**Date picker.** One floating month, week from Monday. The chosen day is filled, today has a soft fill, the keyboard has a ring, so all three can meet on one day. It is always six weeks tall, so the arrows stay under the pointer. For a due date, a line below the month takes a time; for a start date, days after the due date are faded and the line names the due date.

**Name of a conversation.** The number of members, or the state of the person, stands beside the name in small quiet text and never after the tabs, where it would read as one more. Without room it goes out of sight whole, before the name gets shorter.

**Call bar.** A small raised bar in the middle of the title bar: faces, the place, the minutes, mute, leave. It is one quiet surface without a colour of its own, and gone while the page of the call shows the same.

**Page of a call.** Tiles of one size on the sheet, at most four in a row. A camera that is on shows the whole figure on the pastel of the person, one that is off the portrait on grey. Whoever speaks has an accent outline and the bars from the office. A shared screen takes the page and the people move into one row below it. Leaving is the one filled button. It is not red, because red means blocked, overdue, or mentioned.

**What to share.** Where the system does not ask by itself. Screens, then windows, under quiet headings, each a plain icon and its title on one line, cut in the middle because the program stands at the end. About six rows before it scrolls. No row is active at first, so a second Enter shares nothing, and there is no confirm button, because picking a row is the answer.

**Call that rings.** A notice like the others, except that it stays. Answering is filled, declining outlined.

**Meeting in the calendar.** A row without a surface below the raised tasks: a small calendar, the time, the title, all in secondary text. At most two per day of a month.

**Board.** One lane per status, darker than its cards. A cobalt line shows where a dragged card will land. When the board is sorted, the lane lights up instead, because the sort decides the position.

**Task calendar.** One rounded lane per day, paler outside the month, with raised chips: status glyph and title. Today is the only filled number. A title takes two lines when the day has room, then one; narrower days show the key, then its number, then the glyph alone, and the tooltip has the rest. Overdue titles are red, finished ones muted and last. The lane under a dragged task lights up. A task with a start date is a bar; its square end says that it goes on in another week. In the week view a narrow day gives a title three lines. The arrows stand before the name of the month, so its length never moves them.

**Timeline.** Names on the left, days on the right, weekends a shade darker, today a thin cobalt line under the only filled number. Bars take the pale colour of their status with its glyph at the start; a point is the glyph alone. A late task is red and says by how much. Lines between tasks are grey and stay behind the bars; those of the selected task are cobalt.

**Overview.** Short lists first, then quiet facts. No tiles and no large numbers. One bar shows all statuses with their names and counts below it, people have grey bars, and the weeks are green because they count finished work, with only the current one in full colour.

**Goal.** A raised row with owner, title, status in words with an icon, percentage, and one thin grey line per result. On track is green, at risk amber, behind red. The lines stay grey, so only the judgement of a person has a colour.

**Approval request.** An outlined card like the one of a task: an icon for the type, the title, the details, and the state in words. In the sidebar the number that waits is grey, because the red dot belongs to mentions. Approve is the one filled button of the panel; decline stands beside it.

**Priority.** Written out, with an arrow, and only for high and urgent.

**Settings.** Sections on the left, one column of at most 672 on the right. A row holds a label, a short hint, and one control on the right, which moves below when space runs out. Options that change the look are shown as small drawings of the window, in the colours they would give. Without room, the sections shrink to icons with tooltips and the cards stand in two columns. A chosen card has an accent outline; keyboard focus adds a second ring that stands off the card.

**Message.** Portrait, name and time, then the text in a rounded block. Your own messages use a pale cobalt block on the same side as everyone else's. Its controls appear at the top right under the pointer or with the keyboard: react, then everything else. Editing replaces the block with a field that is raised, not floating. A deleted message keeps an outline without a fill.

**Message marks.** One quiet line above the text, with a small icon and words: forwarded, shared task, pinned by whom, saved. No colour, because none of them asks for attention.

**Forwarded message.** An outlined card with a small portrait, name, place, and time, then the text. It has no message fill, so nobody takes it for the words of the sender. A note stands above it in the usual block.

**Saved messages.** Rows like the inbox: who and where, then the text. The button that removes a row takes the place of the time.

**Drafts.** Rows like saved messages, with the picture the sidebar shows for the place. The sidebar marks them with a grey pencil and a grey number, because they ask for nothing. The row Draf is always there, so the rows below it never move while someone writes.

**Forward and share dialog.** The message or the task card first, then the field with the destinations. A chosen destination takes the place of the list, and the keyboard moves on to the note.

**Task picker.** The message in a quiet block, the search field, then at most five rows before it scrolls: status, title, key, assignee. There is no confirm button, because picking a row is the answer and undo follows.

**Shared task.** The usual task card below the note, or alone without one. When the task is gone, the card keeps the title in quiet ink and says so.

**Reaction.** The six quick ones are original drawings from `crates/ui/src/reaction.rs`; any other is the emoji a person chose. A count stands beside it in a pill below the message. An accent outline means you are one of them. The name of a reaction is always in its label and tooltip.

**File on its way.** A small line under the message: how much is there, then **Batalkan**. A problem takes the place of the progress in plain words, with the few ways on beside it. No bar and no colour, because nothing is wrong while it only takes time.

**Search on a server.** What is on this computer shows at once, and what the server finds joins it. The line with the count says that it still looks, or that only loaded messages were searched. More results come with a button at the end.

**Composer.** Floats over the end of the timeline. The send button fills in once there is something to send. One button opens all formats, so the row stays calm in a narrow panel.

**Name suggestions.** A floating list right above the field, at most six rows before it scrolls: portrait, full name, quiet role. It appears without motion and never takes the keyboard from the text.

**Emoji panel.** A floating panel: field, one drawn icon per group, a grid of nine, and a line that names what Enter picks. Emoji are what people say, so they use the system font. The interface never does. Where a file can be sent, a second tab shows GIFs, three in a row; only the chosen one moves.

**Emoji of the company.** As high as the line in a message, so lines keep their distance. Always still.

**Question before a large mention.** A soft line inside the composer, with **Batal** at its end. The send button grows to say how many people it reaches, so there is still one filled button.

**Scheduled message.** A row like a draft, with a clock and the time at the end; its commands stand before the time, which never hides. Above a composer, one quiet line says when the next one goes out.

**Thread card.** Raised on the page Utas: place and what is new, the messages as in the conversation, then reply and open. The selected card has an accent outline instead of a fill, which would swallow your own messages.

**Sides of a page.** Quiet words under the title, 28 high, with a 2 px accent line below the one on screen. They replace the line that would stand there, whose count follows them and hides first when there is no room. Never a second bar.

**Picture in a message.** 224 high at its own shape, or squares of 136 when there are several, with a hairline. Its place is kept while it loads, so nothing moves.

**File card.** Raised, like the task slip: a tile in the hue of its kind, the name, the size, and a menu. In the composer the same content is one soft chip with a remove button. A problem is one quiet sentence below the field, never a dialog.

**Drop surface.** The whole target, dimmed, with a dashed accent outline and one sentence that names what a drop does.

**Viewer.** A large plain dialog: name and facts, five commands as icons, the picture, and arrows only when there are others.

**Document.** Reading comes first: one column of at most 800 wide, headings by weight and size only. The selected line has the fill of a selected row across the column. While writing, the same place shows the text with its marks, and the state of saving stands in the line under the title. Comments and history stand beside the text and lie over it, floating, where the page is below 736 wide. Tasks and people in the text are links on a soft fill.

**Teams.** Rows with the name as it is typed, the first names below it, and a stack of portraits.

**Rules and apps.** They are not people: a square neutral tile with a sign, never a face or a presence colour, and "Otomatis" or "Aplikasi" as a quiet label beside the name. No logos of other companies.

**Rule form.** One sentence, word by word: a quiet label on the left (Di, Ketika, Kalau, Maka) and its choices on the right. No arrows, boxes, or graph.

**Covers.** Signing in and making a workspace take the whole window: one card on the frame, one filled button, and a way back on the left. Three short bars and words tell the step. Where the step is a choice, the rows are the way on: the selected one has the usual soft fill, and there is no filled button. Another way to prove who someone is follows below a quiet divider as an outlined button. The mark of Google on it is the one logo of another company; its form and colours never change, and no page of Google is imitated. What belongs only to the demo stands below the card in meta text, never in it. When the window is too low, the whole cover scrolls.

**Commands.** The list above the composer is the one of `@`, with a tile, the command, and what it does.

**Formatted text.** Bold is semibold in the same ink. Code uses the mono font on the page colour; a block of code adds an outline. Bullets and numbers are quiet. No colour is added, because colour already means something else.

## Motion

Durations 120, 180, 280 ms. Enter `(0.16, 1, 0.3, 1)`, move `(0.2, 0, 0, 1)`.

| Moment | Motion |
|---|---|
| Right panel, by pointer | Offset and fade, 180 |
| Work and Office, by pointer | Fade in, 180; the frame stays still |
| Task dropped on the board or calendar, by pointer | Settles into place, 180 |
| Walking | Feet and arms swing with the distance walked |

Instant: every shortcut, changing channel, hover, typing, sending. Nothing loops at rest. Reduced motion makes every change immediate and removes the walk cycle.

## Office

A cartoon office seen from above and slightly in front: walls with height, textured floors, furniture, and full-body characters. Everything is original vector art, rasterised once per zoom step. No pixel art, because GPUI filters images linearly.

- Things nearer the bottom are drawn over things behind them, so people sit behind their desks.
- Members in a conversation sit in a meeting room. Offline members are absent; their desk keeps their name.
- The near wall of a room is low glass, so nobody is hidden.
- The dark theme shows the office after dark: other floor and wall colours, no sunlight, lit lamps.
- A shut meeting room has a wooden door that slides out of the glass wall. Its label offers **Ketuk**.
- A white bubble above a head shows a wave, a knock, or who is speaking. Only the wave moves, for 2.4 seconds; reduced motion holds it still.
- The minimap uses flat colours of the same floors. Dots carry presence colours; the current member and the visible area are cobalt.
- Names appear from zoom 0.65. The hearing range appears only when someone is in it.

## Copy

- Sentence case. No exclamation marks. No success message when the result is already visible.
- A notification appears only to offer undo, to say why another program could not open a file, to tell about news that is not on screen, or to say that a call rings or a meeting begins. Undo sits in the title bar, clear of titles and controls; news sits at the top right for a few seconds and says who and where, then one line of the words, with at most two buttons.
- Buttons name the result: "Hapus", not "Ya". Add "…" when more input follows.
- Write each language naturally. Do not translate word by word.
- Indonesian times use 09.41 and dates use "Jum, 9 Jan".

| Concept | Indonesian | English |
|---|---|---|
| Work / Office | Kerja / Kantor | Work / Office |
| Inbox | Inbox | Inbox |
| My tasks | Tugas saya | My tasks |
| Channel | Kanal | Channel |
| File | File | File |
| Document | Dokumen | Document |
| Version history | Riwayat versi | Version history |
| Attach files | Lampirkan file | Attach files |
| Join / Leave / Archive | Gabung / Keluar / Arsipkan | Join / Leave / Archive |
| New chat | Obrolan baru | New chat |
| Thread | Utas | Thread |
| Wave / Knock | Sapa / Ketuk | Wave / Knock |
| Make task | Jadikan tugas… | Make task… |
| Attach to / Detach from task | Lampirkan ke tugas… / Lepas dari PG-209 | Attach to task… / Detach from PG-209 |
| Share task | Bagikan ke obrolan… | Share to chat… |
| Subtask / Step | Subtugas / Langkah | Subtask / Step |
| Related / Blocked by / Blocks | Terkait / Diblokir oleh / Memblokir | Related / Blocked by / Blocks |
| Helpers: action / label | Ikut mengerjakan… / Dibantu | see `helper` in `en.yml` |
| Duplicate / Move to project | Duplikat / Pindahkan ke proyek | Duplicate / Move to project |
| Tag / History | Tag / Riwayat | Tag / History |
| Field / Template | Isian / Templat | Field / Template |
| Saved view | Tampilan | View |
| Timeline / Overview | Linimasa / Ringkasan | Timeline / Overview |
| Goal / Check-in | Target / Kabar | Goal / Check-in |
| Approval request | Persetujuan | Approval |
| Repeats | Berulang | Repeats |
| Pin / Unpin | Sematkan / Lepas sematan | Pin / Unpin |
| Save for later / Saved | Simpan untuk nanti / Disimpan | Save for later / Saved |
| Forward | Teruskan… | Forward… |
| Follow / Unfollow thread | Ikuti utas / Berhenti mengikuti utas | Follow / Unfollow thread |
| Send later / Scheduled | Kirim nanti / Terjadwal | Send later / Scheduled |
| Team | Tim | Team |
| Call / Quick call | Panggilan / Obrolan cepat | Call / Quick call |
| Mute / Unmute / Raise hand | Bisukan mikrofon / Nyalakan mikrofon / Angkat tangan | Mute / Unmute / Raise hand |
| Edit | Ubah | Edit |
| Mute a chat / Muted | Bisukan / Dibisukan | Mute / Muted |
| Conversation | Obrolan | Chat, conversation |
| Meeting | Rapat | Meeting |
| Automation / Rule | Otomatisasi / Aturan | Automation / Rule |
| When / If / Then | Ketika / Kalau / Maka | When / If / Then |
| App | Aplikasi | App |
| Workspace | Ruang kerja | Workspace |
| Owner / Admin / Member / Guest | Pemilik / Admin / Anggota / Tamu | Owner / Admin / Member / Guest |
| Deactivate / Reactivate | Nonaktifkan / Aktifkan lagi | Deactivate / Reactivate |
| Everyone / Those here | @kanal / @sini | @channel / @here |
