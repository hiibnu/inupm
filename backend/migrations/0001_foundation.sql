-- The foundation of shared workspaces. docs/ARCHITECTURE.md explains the
-- algorithms that these tables carry.
--
-- Everything inside a workspace has its number in the primary key and in every
-- foreign key, so no row can ever point into another company.
--
-- Limits on IDs match crates/protocol/src/ids.rs.

-- One row. A restored backup gets another epoch, because the numbers after the
-- backup are then given out a second time.
CREATE TABLE server_state (
    only_one boolean PRIMARY KEY DEFAULT true CHECK (only_one),
    epoch bytea NOT NULL CHECK (octet_length(epoch) = 16)
);

INSERT INTO server_state (epoch)
VALUES (decode(replace(gen_random_uuid()::text, '-', ''), 'hex'));

CREATE TABLE accounts (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now()
);

-- When a session was last used is not kept, on purpose.
CREATE TABLE sessions (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- SHA-256 of the 32 random bytes that only the device knows.
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    revoked_at timestamptz
);

CREATE INDEX sessions_of_account ON sessions (account_id);

-- From 2^31 on, so that a workspace that exists only on one computer never has
-- the ID of a shared one. The end keeps `id * 10_000_000` below 2^55, which the
-- files of the application need.
CREATE TABLE workspaces (
    id bigint GENERATED ALWAYS AS IDENTITY
        (START WITH 2147483648 MINVALUE 2147483648 MAXVALUE 3000000000) PRIMARY KEY,
    name text NOT NULL CHECK (name <> ''),
    utc_offset_minutes smallint NOT NULL DEFAULT 420
        CHECK (utc_offset_minutes BETWEEN -840 AND 840),
    created_at timestamptz NOT NULL DEFAULT now()
);

-- Apart from `workspaces`, because every command locks this row, and a foreign
-- key to a workspace must not wait for that.
CREATE TABLE workspace_counters (
    workspace_id bigint PRIMARY KEY REFERENCES workspaces (id) ON DELETE CASCADE,
    -- The number of the last accepted batch.
    seq bigint NOT NULL DEFAULT 0 CHECK (seq >= 0),
    -- Events up to this number are deleted, so a cursor below it cannot catch up.
    forgotten_seq bigint NOT NULL DEFAULT 0
        CHECK (forgotten_seq >= 0 AND forgotten_seq <= seq)
);

CREATE TABLE members (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint GENERATED ALWAYS AS IDENTITY (MAXVALUE 1099511627775),
    account_id bigint NOT NULL REFERENCES accounts (id),
    name text NOT NULL CHECK (name <> ''),
    job text NOT NULL DEFAULT '',
    access text NOT NULL DEFAULT 'member'
        CHECK (access IN ('owner', 'admin', 'member', 'guest')),
    is_active boolean NOT NULL DEFAULT true,
    joined_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (account_id, workspace_id)
);

CREATE TABLE projects (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL CHECK (id > 0 AND id < 4503599627370496),
    name text NOT NULL CHECK (name <> ''),
    prefix text NOT NULL CHECK (prefix ~ '^[A-Z]{2,5}$'),
    -- The only person who sees it. Everyone else sees one without a keeper.
    keeper_id bigint,
    is_archived boolean NOT NULL DEFAULT false,
    -- The highest number that a task ever had here.
    last_number integer NOT NULL DEFAULT 0 CHECK (last_number >= 0),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, prefix),
    FOREIGN KEY (workspace_id, keeper_id) REFERENCES members (workspace_id, id)
);

CREATE TABLE stages (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 72057594037927936),
    project_id bigint NOT NULL,
    kind text NOT NULL
        CHECK (kind IN ('not_started', 'in_progress', 'in_review', 'blocked', 'done')),
    -- Without one it is called what its kind is called in every language.
    name text CHECK (name <> ''),
    color bigint CHECK (color >= 0),
    place integer NOT NULL,
    deleted_at timestamptz,
    PRIMARY KEY (workspace_id, id),
    -- Lets a task prove that its stage belongs to its project.
    UNIQUE (workspace_id, project_id, id),
    UNIQUE (workspace_id, project_id, place) DEFERRABLE INITIALLY IMMEDIATE,
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
        ON DELETE CASCADE
);

CREATE TABLE conversations (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    kind text NOT NULL CHECK (kind IN ('channel')),
    name text NOT NULL CHECK (name <> ''),
    description text NOT NULL DEFAULT '',
    posting text NOT NULL DEFAULT 'everyone' CHECK (posting IN ('everyone', 'managers')),
    project_id bigint,
    is_private boolean NOT NULL DEFAULT false,
    is_archived boolean NOT NULL DEFAULT false,
    -- The highest place that a message ever had here.
    last_position bigint NOT NULL DEFAULT 0 CHECK (last_position >= 0),
    -- The highest place that a member ever had here.
    last_place bigint NOT NULL DEFAULT 0 CHECK (last_place >= 0),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
);

-- What a person may see depends on the projects of their channels.
CREATE INDEX conversations_of_project ON conversations (workspace_id, project_id)
    WHERE project_id IS NOT NULL;

CREATE TABLE conversation_members (
    workspace_id bigint NOT NULL,
    conversation_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- The order they came in. A longer stay has a lower one.
    place bigint NOT NULL,
    is_manager boolean NOT NULL DEFAULT false,
    -- Personal: how far they read. Nobody else is ever sent this.
    seen_position bigint NOT NULL DEFAULT 0 CHECK (seen_position >= 0),
    PRIMARY KEY (workspace_id, conversation_id, member_id),
    UNIQUE (workspace_id, conversation_id, place),
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversations (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX conversations_of_member ON conversation_members (workspace_id, member_id);

CREATE TABLE messages (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    conversation_id bigint NOT NULL,
    position bigint NOT NULL CHECK (position > 0),
    author_id bigint NOT NULL,
    sent_at timestamptz NOT NULL,
    -- What a person wrote, or what the server tells about the conversation, as
    -- a `ChatLine` of the protocol.
    body text CHECK (body <> ''),
    line jsonb,
    is_edited boolean NOT NULL DEFAULT false,
    deleted_at timestamptz,
    CHECK ((body IS NULL) <> (line IS NULL)),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, conversation_id, position),
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversations (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, author_id) REFERENCES members (workspace_id, id)
);

CREATE TABLE tasks (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    project_id bigint NOT NULL,
    number integer NOT NULL CHECK (number > 0),
    title text NOT NULL CHECK (title <> ''),
    description text NOT NULL DEFAULT '',
    stage_id bigint NOT NULL,
    priority text NOT NULL DEFAULT 'normal' CHECK (priority IN ('normal', 'high', 'urgent')),
    owner_id bigint NOT NULL,
    start_on date,
    due_on date,
    -- Minutes since the day began, if someone chose a time.
    due_minute smallint CHECK (due_minute BETWEEN 0 AND 1439),
    -- One order for the whole workspace, in which deleted tasks keep their place.
    rank bigint NOT NULL,
    created_by bigint NOT NULL,
    created_at timestamptz NOT NULL,
    deleted_at timestamptz,
    CHECK (start_on <= due_on),
    CHECK (due_minute IS NULL OR due_on IS NOT NULL),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, project_id, number),
    -- Checked at the end of a statement, so that one can spread all ranks out.
    UNIQUE (workspace_id, rank) DEFERRABLE INITIALLY IMMEDIATE,
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id),
    FOREIGN KEY (workspace_id, project_id, stage_id)
        REFERENCES stages (workspace_id, project_id, id),
    FOREIGN KEY (workspace_id, owner_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, created_by) REFERENCES members (workspace_id, id)
);

-- What was answered, so that a repeated batch is answered in the same way.
-- Holds nothing of what was asked.
CREATE TABLE commands (
    workspace_id bigint NOT NULL,
    member_id bigint NOT NULL,
    id bytea NOT NULL CHECK (octet_length(id) = 16),
    seq bigint NOT NULL CHECK (seq >= 0),
    -- Both are set for a refusal and neither for an accepted batch.
    refused_command integer CHECK (refused_command >= 0),
    refused_reason text
        CHECK (refused_reason IN ('unavailable', 'invalid', 'unsupported')),
    answered_at timestamptz NOT NULL,
    CHECK ((refused_command IS NULL) = (refused_reason IS NULL)),
    PRIMARY KEY (workspace_id, member_id, id),
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id)
        ON DELETE CASCADE
);

-- What changed, never how: only the kind, the ID, and who could see it before
-- and after. The content is read when it is sent, with the rights of that
-- moment.
CREATE TABLE events (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    seq bigint NOT NULL CHECK (seq > 0),
    -- The place among the events of one batch, from 0 on.
    ordinal integer NOT NULL CHECK (ordinal >= 0),
    -- `access` says that a member may have gained or lost the scope in
    -- `after_kind` and `after_id`. It has no record of its own.
    kind text NOT NULL CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'project', 'task', 'access'
    )),
    -- The conversation for a read mark, and the workspace for the workspace.
    record_id bigint,
    -- The scope that held the record before and after. Nothing before means
    -- that it is new, nothing after that it is gone.
    before_kind text CHECK (before_kind IN ('workspace', 'conversation', 'project')),
    before_id bigint,
    after_kind text CHECK (after_kind IN ('workspace', 'conversation', 'project')),
    after_id bigint,
    -- The only person it concerns: the owner of a read mark, or whoever gained
    -- or lost access.
    member_id bigint,
    happened_at timestamptz NOT NULL,
    CHECK (before_kind IS NOT NULL OR after_kind IS NOT NULL),
    CHECK ((before_kind IS NULL) = (before_id IS NULL)),
    CHECK ((after_kind IS NULL) = (after_id IS NULL)),
    CHECK ((kind IN ('read_mark', 'access')) = (member_id IS NOT NULL)),
    CHECK ((kind = 'access') = (record_id IS NULL)),
    CHECK (kind <> 'access' OR after_kind IS NOT NULL),
    PRIMARY KEY (workspace_id, seq, ordinal)
);

-- For deleting old ones.
CREATE INDEX events_by_time ON events (happened_at);
