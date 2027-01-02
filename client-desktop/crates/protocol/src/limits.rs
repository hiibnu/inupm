//! What the server accepts at most, and how texts are cleaned before they are
//! compared or stored.

/// Commands in one batch.
pub const BATCH_COMMANDS: usize = 200;
/// Bytes of a request with commands.
pub const BATCH_BYTES: usize = 2 * 1024 * 1024;
/// Members in one `AddToChannel` or `CreateChannel`.
pub const ADDED_MEMBERS: usize = 200;
/// In characters.
pub const MESSAGE: usize = 20_000;
/// In characters.
pub const TASK_TITLE: usize = 500;
/// In characters.
pub const TASK_DESCRIPTION: usize = 100_000;

/// Messages in one [`Page`](crate::Page) of a lane, and in the timeline of a
/// conversation in a snapshot.
pub const PAGE: usize = 50;
/// Bytes of texts in one of them. The message that goes above it is the last.
pub const PAGE_BYTES: usize = 512 * 1024;
/// Messages in one [`Load::Messages`](crate::Load::Messages).
pub const PIECES: usize = 50;
/// Threads in one [`Load::Threads`](crate::Load::Threads).
pub const THREADS: usize = 15;
/// Replies that come with each of them.
pub const THREAD_REPLIES: usize = 3;
/// Loads that wait for an answer on one connection.
pub const LOADS: usize = 8;
/// Names in [`Replies`](crate::Replies).
pub const REPLY_AUTHORS: usize = 5;
/// Nothing is counted further than this.
pub const COUNTED: u32 = 1_000;
/// Seconds between two frames that say someone is writing.
pub const TYPING_EVERY: u64 = 3;
/// Seconds until such a frame means nothing any more.
pub const TYPING_COUNTS: u64 = 6;

/// People in a group, with the one who starts it.
pub const GROUP: usize = 50;
/// Of a channel, in characters.
pub const CHANNEL_DESCRIPTION: usize = 1_000;
/// Different reactions to one message.
pub const REACTIONS: usize = 50;
/// Pins in one conversation.
pub const PINS: usize = 200;
/// Messages that one person saved in a workspace.
pub const SAVED: usize = 1_000;
/// What someone says they are doing, in characters.
pub const STATUS: usize = 100;
/// Each part of [`Contact`](crate::Contact), in characters.
pub const CONTACT: usize = 120;

/// Files in one message, without those of a quote.
pub const FILES: usize = 10;
/// Bytes of a file in a message.
pub const FILE_BYTES: u64 = 500 * 1024 * 1024;
/// In characters.
pub const FILE_NAME: usize = 255;
/// Bytes of a photo, and of an emoji.
pub const PICTURE_BYTES: u64 = 512 * 1024;
/// Pixels along each side of a photo or an emoji.
pub const PICTURE_SIDE: u32 = 1_024;
/// In characters.
pub const EMOJI_NAME: usize = 24;
/// Emoji of a workspace that are not deleted.
pub const EMOJI: usize = 500;

/// Tasks in one `CreateTasks`, and plans in one template.
pub const TASKS_AT_ONCE: usize = 500;
/// Of a template, in all its texts together, in characters.
pub const TEMPLATE_TEXTS: usize = 500_000;
/// Living ones in one project.
pub const TEMPLATES: usize = 100;
/// In characters.
pub const TEMPLATE_NAME: usize = 40;
/// Shared projects of a workspace, with the archived ones.
pub const PROJECTS: usize = 500;
/// Living ones in one project.
pub const STAGES: usize = 50;
/// Living ones in one project.
pub const FIELDS: usize = 50;
/// Living ones in one field.
pub const OPTIONS: usize = 100;
/// Of a status, a field, an option, and a tag, in characters.
pub const LABEL_NAME: usize = 24;
/// What a task says in a field for a text, in characters.
pub const FIELD_TEXT: usize = 500;
/// Living tags that are not private, and private ones of one person.
pub const TAGS: usize = 1_000;
/// The same with those that were deleted or merged, which are kept.
pub const TAGS_EVER: usize = 5_000;
/// Tags on one task.
pub const TASK_TAGS: usize = 50;
/// Helpers of one task.
pub const HELPERS: usize = 50;
/// Living steps of one task.
pub const STEPS: usize = 200;
/// In characters.
pub const STEP: usize = 500;
/// Living parts of one task.
pub const PARTS: usize = 200;
/// Relations of one task.
pub const RELATIONS: usize = 100;
/// Files of one task, without those of its comments. A comment has at most
/// [`FILES`].
pub const TASK_FILES: usize = 50;
/// In characters.
pub const COMMENT: usize = 20_000;
/// Living comments on one task.
pub const COMMENTS: usize = 5_000;
/// Entries in one page of a history.
pub const HISTORY_PAGE: usize = 50;
/// Changes that the overview of a project names.
pub const LATEST_CHANGES: usize = 6;
/// Messages in one page of those about a task.
pub const TALK_PAGE: usize = 20;
/// Tasks in one answer to [`Load::TasksIn`](crate::Load::TasksIn).
pub const TASKS_IN: usize = 5_000;
/// Minutes in which changes of the same thing by one person count as one.
pub const HISTORY_MERGE: i64 = 5;

/// Rows in one [`Load::Inbox`](crate::Load::Inbox).
pub const INBOX_ROWS: usize = 30;
/// Items in one command.
pub const INBOX_ITEMS: usize = 200;
/// Items of one person. The hourly cleaning removes the lowest above it.
pub const INBOX_KEPT: usize = 1_000;
/// Days after [`InboxItem::shown_at`](crate::InboxItem::shown_at) until an item
/// is removed. One that is put off stays until it was back that long.
pub const INBOX_DAYS: i64 = 90;
/// Days until the last time that something can be put off to, or sent.
pub const LATER_DAYS: i64 = 730;
/// Messages of one person that wait, with those that could not be sent.
pub const SCHEDULED: usize = 200;
/// Living ones in a workspace.
pub const TEAMS: usize = 200;
/// People in one.
pub const TEAM: usize = 500;
/// Living ones of one person.
pub const SECTIONS: usize = 50;
/// In characters.
pub const SECTION_NAME: usize = 40;
/// Conversations in the order of one person.
pub const ROWS: usize = 5_000;
/// Living ones of one person.
pub const VIEWS: usize = 200;
/// In characters.
pub const VIEW_NAME: usize = 32;
/// Of what a view shows and how, in characters.
pub const VIEW_SETUP: usize = 4_000;
/// Of one person.
pub const KEYWORDS: usize = 30;
/// In characters.
pub const KEYWORD: usize = 40;
/// Of one person.
pub const DRAFTS: usize = 500;
/// Other words that one draft keeps.
pub const DRAFT_OTHERS: usize = 5;
/// Seconds without a key until a draft is sent.
pub const DRAFT_REST: u64 = 3;
/// Seconds until it is sent although someone goes on writing.
pub const DRAFT_EVERY: u64 = 15;

/// In one [`Command::TakeOver`](crate::Command::TakeOver). A device with more
/// sends several.
pub const KEPT_CHOICES: usize = 2_000;
/// The same for views.
pub const KEPT_VIEWS: usize = 100;

/// Bytes of a snapshot that the application takes.
pub const SNAPSHOT_BYTES: usize = 256 * 1024 * 1024;
/// Of that: what all shared projects hold together, as it goes over the wire.
pub const SHARED_BYTES: i64 = 128 * 1024 * 1024;
/// What one person holds alone: their private project, drafts, messages that
/// wait, and views.
pub const OWN_BYTES: i64 = 32 * 1024 * 1024;
/// Texts of messages in one snapshot. Conversations share it evenly.
pub const SNAPSHOT_MESSAGES: usize = 64 * 1024 * 1024;

/// Of what someone looks for, in characters.
pub const SEARCH: usize = 200;
/// What one page of a search holds.
pub const FOUND: usize = 30;

/// People in one call.
pub const CALL_PEOPLE: usize = 25;
/// Pictures that one application receives at once.
pub const CALL_PICTURES: usize = 9;
/// How long a call rings, in seconds.
pub const CALL_RINGS: u64 = 30;

/// Of a meeting, in characters.
pub const MEETING_TITLE: usize = 80;
/// In characters.
pub const MEETING_NOTE: usize = 2_000;
/// How long one can take.
pub const MEETING_MINUTES: u32 = 24 * 60;
/// Those of one conversation that are neither over nor cancelled.
pub const MEETINGS: usize = 200;
/// Days after its end until a meeting is not loaded any more.
pub const MEETING_DAYS: i64 = 60;
/// Minutes before it begins from when on people can go there.
pub const MEETING_OPENS: u32 = 10;
/// Living rooms for meetings in a workspace.
pub const MEETING_ROOMS: usize = 100;
/// Of a room for meetings, in characters.
pub const MEETING_ROOM_NAME: usize = 40;
/// The next meetings in a room that its record tells of. The server checks the
/// later ones too.
pub const ROOM_BOOKINGS: usize = 200;

/// Of a request for approval, in characters.
pub const APPROVAL_TITLE: usize = 120;
/// In characters.
pub const APPROVAL_NOTE: usize = 2_000;
/// Of an answer to one, in characters.
pub const APPROVAL_REASON: usize = 1_000;
/// Of one request.
pub const APPROVERS: usize = 20;
/// Days after it was asked for until one that is settled is not loaded any more.
pub const APPROVAL_DAYS: i64 = 365;
/// Those of one person that are loaded, for them and for the approvers.
pub const APPROVALS: usize = 1_000;
/// From the first to the last day of one leave.
pub const LEAVE_DAYS: i32 = 366;
/// Work days of annual leave in a year, unless a manager gave someone others.
pub const ANNUAL_LEAVE: u32 = 12;
/// The most that a manager can give.
pub const LEAVE_QUOTA: u32 = 366;
/// Those that a workspace keeps, of every year.
pub const HOLIDAYS: usize = 200;
pub const HOLIDAY_NAME: usize = 80;
/// Leaves of one person that others are told of, the next ones.
pub const AWAY: usize = 20;

/// Of a document, in characters.
pub const DOC_TITLE: usize = 200;
/// In characters. A `WriteDoc` has it twice, which must fit in [`BATCH_BYTES`].
pub const DOC: usize = 100_000;
/// Living ones in one channel or project.
pub const DOCS: usize = 1_000;
/// Minutes after its beginning in which one person goes on with a version.
pub const DOC_SITTING: i64 = 30;
/// Versions that a document keeps. Which go is in section 91.
pub const DOC_VERSIONS: usize = 200;
/// Bytes of the texts of all of them, without the one of now.
pub const DOC_VERSIONS_BYTES: i64 = 8 * 1024 * 1024;
/// Versions in one page, unless their texts are above [`PAGE_BYTES`] before.
pub const DOC_VERSIONS_PAGE: usize = 50;
/// Living ones on one document. Each is at most [`COMMENT`] long.
pub const DOC_COMMENTS: usize = 500;
/// To one of them, each at most [`COMMENT`] long.
pub const DOC_ANSWERS: usize = 100;
/// What a comment keeps of its line, in characters.
pub const PASSAGE: usize = 2_000;

/// Of a goal and of a result, in characters.
pub const GOAL_TITLE: usize = 120;
/// What a result counts, in characters.
pub const GOAL_UNIT: usize = 40;
/// Of one goal.
pub const GOAL_RESULTS: usize = 5;
/// The same with those that were taken out, which are kept.
pub const GOAL_RESULTS_EVER: usize = 50;
/// Projects that one goal is linked to.
pub const GOAL_PROJECTS: usize = 50;
/// Tasks that are linked to one goal by themselves.
pub const GOAL_TASKS: usize = 200;
/// Living ones in a workspace, of all quarters.
pub const GOALS: usize = 1_000;
/// Living ones about one goal.
pub const CHECK_INS: usize = 500;
/// Of a check-in, in characters.
pub const CHECK_IN_NOTE: usize = 2_000;

/// Of a rule, in characters.
pub const RULE_NAME: usize = 48;
/// Of what a rule posts or tells, in characters.
pub const RULE_TEXT: usize = 2_000;
/// Of a task or a request that a rule makes, in characters.
pub const RULE_TITLE: usize = 200;
/// That set one rule off.
pub const RULE_WORDS: usize = 20;
/// In characters.
pub const RULE_WORD: usize = 60;
pub const RULE_CONDITIONS: usize = 2;
pub const RULE_DEEDS: usize = 3;
/// Living ones in a workspace.
pub const RULES: usize = 200;
/// So many rules can set each other off in a row.
pub const RULE_CHAIN: usize = 3;
/// So often one rule answers within a minute. What comes after that is left out.
pub const RULE_RUNS_A_MINUTE: i32 = 40;
/// Runs that are kept of each rule.
pub const RULE_RUNS: usize = 50;

/// Entries of the audit in one page.
pub const AUDIT_PAGE: usize = 100;
/// Days until an entry goes for good.
pub const AUDIT_DAYS: i64 = 365;

/// Days of attendance that people see of themselves, with today.
pub const ATTENDANCE_DAYS: i32 = 31;
/// So many months before this one they can still read.
pub const ATTENDANCE_MONTHS: u32 = 12;
/// So often somebody can come, pause, and go on one day.
pub const ATTENDANCE_MARKS: usize = 50;

/// Deals of one workspace, also those that were won or lost. An application
/// reads at most 2 MiB in one answer, and one from before contacts 1 MiB.
pub const DEALS: usize = 1_000;
/// Whom a deal is with, in characters.
pub const DEAL_CLIENT: usize = 80;
/// What it is about, in characters.
pub const DEAL_TITLE: usize = 120;
/// Whom to speak to, in characters.
pub const DEAL_CONTACT: usize = 80;
/// In rupiah. All deals together still fit into the amounts of the application.
pub const DEAL_VALUE: i64 = 1_000_000_000_000;
/// Contacts of one workspace, for which the same holds as for [`DEALS`].
pub const CONTACTS: usize = 1_000;
/// The name of one, in characters, as long as [`DEAL_CONTACT`].
pub const CONTACT_NAME: usize = DEAL_CONTACT;
/// What they do there, in characters.
pub const CONTACT_JOB: usize = 80;
/// In characters.
pub const CONTACT_PHONE: usize = 40;
/// In characters.
pub const CONTACT_EMAIL: usize = 200;

/// Living updates of one project.
pub const PROJECT_UPDATES: usize = 1_000;
/// Of one of them, in characters.
pub const UPDATE_NOTE: usize = 2_000;
/// In one page, so that the longest ones fit into one answer.
pub const UPDATES_PAGE: usize = 50;

/// Repositories at GitHub that a workspace is connected to.
pub const HOOKS: usize = 20;
/// `owner/name` at GitHub, in characters.
pub const REPOSITORY: usize = 140;
/// Of a branch, in characters. What is longer is cut, like the two below.
pub const BRANCH: usize = 255;
/// Of the first line of a commit, in characters.
pub const COMMIT_TITLE: usize = 200;
/// Of a person at GitHub, in characters.
pub const GITHUB_NAME: usize = 100;

/// Addresses in one [`Invite`](crate::Invite).
pub const INVITED_AT_ONCE: usize = 20;
/// Of a person, in characters.
pub const PERSON_NAME: usize = 60;
/// What a computer is called, in characters.
pub const DEVICE_NAME: usize = 80;
/// In characters.
pub const JOB: usize = 80;
/// In characters.
pub const WORKSPACE_NAME: usize = 32;
/// In characters.
pub const CHANNEL_NAME: usize = 60;
/// In characters.
pub const PROJECT_NAME: usize = 40;
/// Whom a project is for, in characters.
pub const PROJECT_CLIENT: usize = 80;
/// The kind of work that a project is, in characters.
pub const PROJECT_CATEGORY: usize = 40;
/// Of an address, in characters, as mail servers have it.
const EMAIL: usize = 254;
/// The same for what stands before the `@`.
const MAILBOX: usize = 64;

/// Whether the database can hold a text, which has no place for the character
/// zero, and whether it is short enough.
pub fn fits(text: &str, most: usize) -> bool {
    !text.contains('\0') && text.chars().nth(most).is_none()
}

/// A title is always one line without spaces to spare.
pub fn clean_title(typed: &str) -> String {
    typed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The last part of a path, without anything that a system could take for more
/// than a name: slashes, control characters, and signs that turn the direction
/// of writing. Empty if nothing is left.
pub fn clean_file_name(typed: &str) -> String {
    let name = typed.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = clean_title(&name.chars().filter(|it| is_plain(*it)).collect::<String>());
    let is_only_dots = name.chars().all(|it| it == '.');
    if is_only_dots { String::new() } else { name }
}

/// Neither a control character nor a sign that turns the direction of writing.
fn is_plain(it: char) -> bool {
    !it.is_control()
        && !matches!(it, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// One line of words that nobody here typed, without anything that could look
/// like more than words, and cut after so many characters.
pub fn clean_line(told: &str, most: usize) -> String {
    let words = told
        .chars()
        .filter(|it| it.is_whitespace() || is_plain(*it));
    let line = clean_title(&words.collect::<String>());
    line.chars().take(most).collect()
}

/// Messages and descriptions keep their lines.
pub fn clean_text(typed: &str) -> &str {
    typed.trim()
}

/// An address in the one form that is compared and stored, or nothing if it is
/// none. Only sending something proves it. Plain letters only, because two that
/// look the same must not be two accounts.
pub fn clean_email(typed: &str) -> Option<String> {
    let email = typed.trim().to_ascii_lowercase();
    let (mailbox, host) = email.split_once('@')?;
    let is_plain = |it: u8| it.is_ascii_alphanumeric() || matches!(it, b'-' | b'_' | b'+');
    let is_host = |label: &str| {
        let is_plain = |it: u8| it.is_ascii_alphanumeric() || it == b'-';
        (1..=63).contains(&label.len())
            && label.bytes().all(is_plain)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let is_good = email.len() <= EMAIL
        && mailbox.len() <= MAILBOX
        && mailbox
            .split('.')
            .all(|it| !it.is_empty() && it.bytes().all(is_plain))
        && host.contains('.')
        && host.split('.').all(is_host);
    is_good.then_some(email)
}
