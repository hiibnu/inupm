-- Whole chats: direct conversations and groups, threads, reactions, pins, saved
-- messages, files, photos, emoji, and looking for things.
-- docs/ARCHITECTURE.md, sections 20 to 28, explains the algorithms.
--
-- Everything that is new here fits what is there: every message so far stands in
-- a channel, replies to nothing, and brings nothing along.

-- Comes with PostgreSQL and may be installed by the owner of the database.
CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- The form in which texts are compared when someone looks for words. Does the
-- same as `Query` in the domain, which folds the words.
CREATE FUNCTION folded(words text) RETURNS text
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN replace(replace(lower(words COLLATE "pg_c_utf8"), U&'\0307', ''), U&'\03C2', U&'\03C3');


-- Files

-- One object in the folder of files. The row is there before the object and
-- goes after it, so nothing in the folder is ever forgotten.
CREATE TABLE blobs (
    -- Random. Says nothing about what is in it.
    name text PRIMARY KEY CHECK (name ~ '^[0-9a-f]{32}$'),
    workspace_id bigint NOT NULL REFERENCES workspaces (id),
    size bigint NOT NULL CHECK (size BETWEEN 1 AND 8388608),
    made_at timestamptz NOT NULL DEFAULT now(),
    -- From here on nothing may use it any more, and the object goes.
    condemned_at timestamptz
);

CREATE INDEX blobs_by_time ON blobs (made_at);

CREATE TABLE files (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    uploader_id bigint NOT NULL,
    purpose text NOT NULL CHECK (purpose IN ('message', 'photo', 'emoji')),
    name text NOT NULL CHECK (name <> ''),
    size bigint NOT NULL CHECK (size BETWEEN 1 AND 524288000),
    -- By the end of the name, as `FileKind` in the domain.
    kind text NOT NULL CHECK (kind IN (
        'picture', 'document', 'sheet', 'slides', 'media', 'archive', 'other'
    )),
    -- What the first bytes are. Only these are ever shown as a picture.
    format text CHECK (format IN ('png', 'jpeg', 'gif', 'webp')),
    width integer CHECK (width > 0),
    height integer CHECK (height > 0),
    made_at timestamptz NOT NULL DEFAULT now(),
    -- Every part is there.
    finished_at timestamptz,
    -- Since when the hourly cleaning finds nothing that uses it. It goes a day
    -- later, so whatever is taken back until then still finds it.
    unused_at timestamptz,
    -- What a finished file can be used for. Lets everything that uses one prove
    -- that it is whole and meant for that.
    ready_for text GENERATED ALWAYS AS (CASE WHEN finished_at IS NOT NULL THEN purpose END) STORED,
    folded_name text GENERATED ALWAYS AS (folded(name)) STORED,
    CONSTRAINT a_picture_has_a_size CHECK (num_nonnulls(format, width, height) IN (0, 3)),
    CONSTRAINT a_photo_is_small CHECK (
        purpose = 'message'
        OR size <= 524288 AND (finished_at IS NULL OR format IS NOT NULL)
            AND coalesce(width, 1) <= 1024 AND coalesce(height, 1) <= 1024
    ),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, id, ready_for),
    FOREIGN KEY (workspace_id, uploader_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX files_by_name ON files USING gin (folded_name gin_trgm_ops);
CREATE INDEX unused_files ON files (unused_at) WHERE unused_at IS NOT NULL;

CREATE TABLE file_parts (
    workspace_id bigint NOT NULL,
    file_id bigint NOT NULL,
    -- From 0 on. All but the last one have 8 MiB.
    number integer NOT NULL CHECK (number BETWEEN 0 AND 62),
    hash hash NOT NULL,
    blob text NOT NULL UNIQUE REFERENCES blobs (name),
    PRIMARY KEY (workspace_id, file_id, number),
    FOREIGN KEY (workspace_id, file_id) REFERENCES files (workspace_id, id) ON DELETE CASCADE
);

-- How much room the files of a workspace take, or will take once their upload
-- ends. Kept by the trigger below, so it cannot drift.
CREATE TABLE file_storage (
    workspace_id bigint PRIMARY KEY REFERENCES workspaces (id) ON DELETE CASCADE,
    used_bytes bigint NOT NULL CHECK (used_bytes >= 0)
);

CREATE FUNCTION count_storage() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        INSERT INTO file_storage AS there (workspace_id, used_bytes)
        VALUES (NEW.workspace_id, NEW.size)
        ON CONFLICT (workspace_id) DO UPDATE SET used_bytes = there.used_bytes + NEW.size;
    ELSE
        -- Without a row the whole workspace is going.
        UPDATE file_storage SET used_bytes = used_bytes - OLD.size
        WHERE workspace_id = OLD.workspace_id;
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER count_storage AFTER INSERT OR DELETE ON files
    FOR EACH ROW EXECUTE FUNCTION count_storage();

CREATE FUNCTION keep_a_size() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'a file keeps its size'
        USING ERRCODE = 'check_violation', CONSTRAINT = 'keep_a_size';
END
$$;

CREATE TRIGGER keep_a_size BEFORE UPDATE OF size, purpose, uploader_id ON files
    FOR EACH ROW
    WHEN (ROW (OLD.size, OLD.purpose, OLD.uploader_id)
        IS DISTINCT FROM ROW (NEW.size, NEW.purpose, NEW.uploader_id))
    EXECUTE FUNCTION keep_a_size();


-- People. Everything is chosen by them. Whether someone is there is stored
-- nowhere.

ALTER TABLE members
    -- `Look` and `Contact` of the protocol.
    ADD COLUMN look jsonb CHECK (jsonb_typeof(look) = 'object'),
    ADD COLUMN contact jsonb CHECK (jsonb_typeof(contact) = 'object'),
    ADD COLUMN availability text NOT NULL DEFAULT 'open'
        CHECK (availability IN ('open', 'focusing', 'in_conversation', 'away')),
    ADD COLUMN status text CHECK (status <> ''),
    ADD COLUMN status_until timestamptz,
    ADD COLUMN photo_id bigint,
    ADD COLUMN photo_use text GENERATED ALWAYS AS ('photo') STORED,
    ADD CONSTRAINT an_end_needs_a_status CHECK (status IS NOT NULL OR status_until IS NULL),
    ADD CONSTRAINT a_photo_is_one FOREIGN KEY (workspace_id, photo_id, photo_use)
        REFERENCES files (workspace_id, id, ready_for);

CREATE UNIQUE INDEX one_member_for_a_photo ON members (workspace_id, photo_id)
    WHERE photo_id IS NOT NULL;

CREATE TABLE emoji (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    name text NOT NULL CHECK (name ~ '^[a-z0-9]+(_[a-z0-9]+)*$' AND length(name) <= 24),
    file_id bigint NOT NULL,
    file_use text GENERATED ALWAYS AS ('emoji') STORED,
    added_by bigint NOT NULL,
    -- Old messages go on showing a deleted one.
    deleted_at timestamptz,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, file_id),
    FOREIGN KEY (workspace_id, file_id, file_use) REFERENCES files (workspace_id, id, ready_for),
    FOREIGN KEY (workspace_id, added_by) REFERENCES members (workspace_id, id)
);

CREATE UNIQUE INDEX one_emoji_with_a_name ON emoji (workspace_id, name)
    WHERE deleted_at IS NULL;


-- Conversations

ALTER TABLE conversations
    DROP CONSTRAINT conversations_kind_check,
    DROP CONSTRAINT conversations_name_check,
    ADD CONSTRAINT conversations_kind_check CHECK (kind IN ('channel', 'direct', 'group')),
    -- The two of a direct conversation, the lower number first.
    ADD COLUMN low_member_id bigint,
    ADD COLUMN high_member_id bigint,
    ADD CONSTRAINT only_a_channel_has_a_name CHECK ((kind = 'channel') = (name <> '')),
    ADD CONSTRAINT only_a_channel_can_be_set_up CHECK (
        kind = 'channel'
        OR is_private AND NOT is_archived AND posting = 'everyone' AND description = ''
            AND project_id IS NULL
    ),
    ADD CONSTRAINT a_direct_one_has_two CHECK (
        num_nonnulls(low_member_id, high_member_id) = CASE kind WHEN 'direct' THEN 2 ELSE 0 END
        AND (low_member_id < high_member_id) IS NOT FALSE
    ),
    ADD FOREIGN KEY (workspace_id, low_member_id) REFERENCES members (workspace_id, id),
    ADD FOREIGN KEY (workspace_id, high_member_id) REFERENCES members (workspace_id, id);

CREATE UNIQUE INDEX one_direct_for_a_pair
    ON conversations (workspace_id, low_member_id, high_member_id)
    WHERE kind = 'direct';

-- A private one may have the name of another channel. Refusing that would tell
-- that the other one exists.
CREATE UNIQUE INDEX one_open_channel_with_a_name ON conversations (workspace_id, name)
    WHERE kind = 'channel' AND NOT is_private;

-- The people of a direct conversation never change, a group keeps two, and only
-- channels have managers. Looks at the end of the transaction, so the people can
-- come after the conversation.
CREATE FUNCTION keep_company() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    chat conversations;
    place bigint;
BEGIN
    IF TG_TABLE_NAME = 'conversations' THEN
        place := NEW.id;
    ELSIF TG_OP = 'DELETE' THEN
        place := OLD.conversation_id;
    ELSE
        place := NEW.conversation_id;
    END IF;
    SELECT * INTO chat FROM conversations
    WHERE id = place
        AND workspace_id = CASE TG_OP WHEN 'DELETE' THEN OLD.workspace_id ELSE NEW.workspace_id END;
    IF NOT FOUND OR chat.kind = 'channel' THEN
        RETURN NULL;
    END IF;
    IF (
        SELECT count(*) < 2 OR bool_or(is_manager)
            OR chat.kind = 'direct' AND (
                count(*) <> 2
                OR bool_or(member_id NOT IN (chat.low_member_id, chat.high_member_id))
            )
        FROM conversation_members
        WHERE workspace_id = chat.workspace_id AND conversation_id = chat.id
    ) THEN
        RAISE EXCEPTION 'a chat keeps its people'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'keep_company';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER keep_company AFTER INSERT OR UPDATE OF kind ON conversations
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (NEW.kind <> 'channel') EXECUTE FUNCTION keep_company();

CREATE CONSTRAINT TRIGGER keep_company
    AFTER INSERT OR DELETE OR UPDATE OF member_id, is_manager ON conversation_members
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION keep_company();


-- Messages

ALTER TABLE messages
    DROP CONSTRAINT messages_body_check,
    -- The message that this one replies to, in the same conversation.
    ADD COLUMN thread_id bigint,
    -- The second name of a reply that also stands in the conversation.
    ADD COLUMN echo_id bigint CHECK (echo_id > 0 AND echo_id < 36028797018963968),
    ADD COLUMN is_reply boolean NOT NULL GENERATED ALWAYS AS (thread_id IS NOT NULL) STORED,
    ADD COLUMN thread_is_reply boolean
        GENERATED ALWAYS AS (CASE WHEN thread_id IS NOT NULL THEN false END) STORED,
    -- The living replies. Kept by the trigger below.
    ADD COLUMN reply_count integer NOT NULL DEFAULT 0 CHECK (reply_count >= 0),
    ADD COLUMN last_reply_position bigint,
    ADD COLUMN last_reply_at timestamptz,
    -- What was passed on, as it was. The source may be gone by now.
    ADD COLUMN quote_author_id bigint,
    ADD COLUMN quote_sent_at timestamptz,
    ADD COLUMN quote_body text,
    ADD COLUMN source_conversation_id bigint,
    ADD COLUMN source_message_id bigint,
    ADD COLUMN source_thread_id bigint,
    -- Of every file in it, also in the quote, one in a line. For looking for
    -- them together with the words.
    ADD COLUMN file_names text NOT NULL DEFAULT '',
    -- Deleted for good. The row stays only for the replies to it.
    ADD COLUMN emptied_at timestamptz,
    ADD CONSTRAINT a_message_says_something CHECK (
        body <> '' OR file_names <> '' OR quote_author_id IS NOT NULL OR emptied_at IS NOT NULL
        OR line IS NOT NULL
    ),
    ADD CONSTRAINT an_empty_one_holds_nothing CHECK (
        emptied_at IS NULL
        OR deleted_at IS NOT NULL AND body = '' AND file_names = '' AND quote_author_id IS NULL
    ),
    ADD CONSTRAINT a_line_is_only_a_line CHECK (
        line IS NULL
        OR thread_id IS NULL AND quote_author_id IS NULL AND file_names = '' AND reply_count = 0
            AND deleted_at IS NULL
    ),
    ADD CONSTRAINT only_a_reply_is_echoed CHECK (echo_id IS NULL OR thread_id IS NOT NULL),
    ADD CONSTRAINT an_echo_has_its_own_name CHECK (echo_id <> id),
    ADD CONSTRAINT a_quote_is_whole CHECK (
        num_nonnulls(quote_author_id, quote_sent_at, quote_body, source_conversation_id,
            source_message_id) IN (0, 5)
        AND (source_thread_id IS NULL OR source_message_id IS NOT NULL)
    ),
    ADD CONSTRAINT replies_have_a_last_one CHECK (
        num_nonnulls(last_reply_position, last_reply_at) = CASE reply_count WHEN 0 THEN 0 ELSE 2 END
    ),
    ADD CONSTRAINT one_message_for_an_echo UNIQUE (workspace_id, echo_id),
    ADD CONSTRAINT messages_in_a_conversation UNIQUE (workspace_id, conversation_id, id),
    ADD CONSTRAINT messages_by_kind UNIQUE (workspace_id, conversation_id, id, is_reply),
    ADD CONSTRAINT a_thread_begins_with_no_reply
        FOREIGN KEY (workspace_id, conversation_id, thread_id, thread_is_reply)
        REFERENCES messages (workspace_id, conversation_id, id, is_reply),
    ADD FOREIGN KEY (workspace_id, quote_author_id) REFERENCES members (workspace_id, id),
    ADD FOREIGN KEY (workspace_id, source_conversation_id)
        REFERENCES conversations (workspace_id, id);

-- What people look for. Nothing for a line.
ALTER TABLE messages ADD COLUMN searched text GENERATED ALWAYS AS (
    folded(body || E'\n' || coalesce(quote_body, '') || E'\n' || file_names)
) STORED;

CREATE INDEX messages_by_word ON messages USING gin (searched gin_trgm_ops)
    WHERE deleted_at IS NULL AND searched IS NOT NULL;
CREATE INDEX messages_by_time ON messages (workspace_id, sent_at, id)
    WHERE deleted_at IS NULL AND searched IS NOT NULL;

CREATE INDEX messages_with_files ON messages (workspace_id, sent_at, id)
    WHERE deleted_at IS NULL AND file_names <> '';

-- A window of the timeline and one of a thread. What is deleted is in neither,
-- unless its place is left.
CREATE INDEX timeline ON messages (workspace_id, conversation_id, position)
    WHERE (thread_id IS NULL OR echo_id IS NOT NULL) AND (deleted_at IS NULL OR reply_count > 0);
CREATE INDEX replies ON messages (workspace_id, thread_id, position)
    WHERE thread_id IS NOT NULL;
CREATE INDEX messages_to_empty ON messages (deleted_at)
    WHERE deleted_at IS NOT NULL AND emptied_at IS NULL;

CREATE FUNCTION count_replies() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        -- A new reply is always the last one.
        IF NEW.deleted_at IS NULL THEN
            UPDATE messages SET reply_count = reply_count + 1,
                last_reply_position = greatest(last_reply_position, NEW.position),
                last_reply_at = greatest(last_reply_at, NEW.sent_at)
            WHERE workspace_id = NEW.workspace_id AND id = NEW.thread_id;
        END IF;
    ELSE
        UPDATE messages AS head SET reply_count = living.count,
            last_reply_position = living.position, last_reply_at = living.sent_at
        FROM (
            SELECT count(*) AS count, max(position) AS position, max(sent_at) AS sent_at
            FROM messages
            WHERE workspace_id = NEW.workspace_id AND thread_id = NEW.thread_id
                AND deleted_at IS NULL
        ) AS living
        WHERE head.workspace_id = NEW.workspace_id AND head.id = NEW.thread_id;
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER count_new_replies AFTER INSERT ON messages
    FOR EACH ROW WHEN (NEW.thread_id IS NOT NULL) EXECUTE FUNCTION count_replies();
CREATE TRIGGER count_living_replies AFTER UPDATE OF deleted_at ON messages
    FOR EACH ROW
    WHEN (NEW.thread_id IS NOT NULL AND (OLD.deleted_at IS NULL) <> (NEW.deleted_at IS NULL))
    EXECUTE FUNCTION count_replies();

CREATE TABLE message_files (
    workspace_id bigint NOT NULL,
    message_id bigint NOT NULL,
    file_id bigint NOT NULL,
    file_use text GENERATED ALWAYS AS ('message') STORED,
    -- From 0 on, for its own files and for those of the quote.
    place smallint NOT NULL CHECK (place BETWEEN 0 AND 9),
    -- Came with what was passed on.
    is_quoted boolean NOT NULL,
    -- The author took it out. It can come back for 30 days.
    removed_at timestamptz,
    CONSTRAINT a_quote_keeps_its_files CHECK (NOT is_quoted OR removed_at IS NULL),
    PRIMARY KEY (workspace_id, message_id, file_id),
    UNIQUE (workspace_id, message_id, is_quoted, place),
    FOREIGN KEY (workspace_id, message_id) REFERENCES messages (workspace_id, id)
        ON DELETE CASCADE,
    -- Without a cascade: a file that a message holds cannot go.
    FOREIGN KEY (workspace_id, file_id, file_use) REFERENCES files (workspace_id, id, ready_for)
);

-- Sent once. Everywhere else it was passed on.
CREATE UNIQUE INDEX one_message_for_a_file ON message_files (workspace_id, file_id)
    WHERE NOT is_quoted;
CREATE INDEX messages_of_file ON message_files (workspace_id, file_id);
CREATE INDEX files_to_forget ON message_files (removed_at) WHERE removed_at IS NOT NULL;

CREATE TABLE reactions (
    workspace_id bigint NOT NULL,
    message_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- `drawn:agree`, `plain:` and the emoji itself, or `custom:` and its ID.
    emoji text NOT NULL,
    custom_id bigint,
    at timestamptz NOT NULL,
    CONSTRAINT an_emoji_has_a_kind CHECK (
        CASE
            WHEN emoji LIKE 'custom:%' THEN emoji = 'custom:' || custom_id IS TRUE
            ELSE custom_id IS NULL
                AND emoji ~ '^(drawn:(agree|love|done|seen|celebrate|funny)|plain:.{1,16})$'
        END
    ),
    PRIMARY KEY (workspace_id, message_id, emoji, member_id),
    FOREIGN KEY (workspace_id, message_id) REFERENCES messages (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, custom_id) REFERENCES emoji (workspace_id, id)
);

CREATE TABLE pins (
    workspace_id bigint NOT NULL,
    message_id bigint NOT NULL,
    conversation_id bigint NOT NULL,
    pinned_by bigint NOT NULL,
    at timestamptz NOT NULL,
    PRIMARY KEY (workspace_id, message_id),
    FOREIGN KEY (workspace_id, conversation_id, message_id)
        REFERENCES messages (workspace_id, conversation_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, pinned_by) REFERENCES members (workspace_id, id)
);

CREATE INDEX pins_of_conversation ON pins (workspace_id, conversation_id);

-- Personal, like the two marks. Nobody else is ever sent any of them.
CREATE TABLE saved_messages (
    workspace_id bigint NOT NULL,
    member_id bigint NOT NULL,
    message_id bigint NOT NULL,
    conversation_id bigint NOT NULL,
    at timestamptz NOT NULL,
    PRIMARY KEY (workspace_id, member_id, message_id),
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, conversation_id, message_id)
        REFERENCES messages (workspace_id, conversation_id, id) ON DELETE CASCADE
);

CREATE INDEX saved_by_message ON saved_messages (workspace_id, message_id);

CREATE TABLE thread_marks (
    workspace_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- The message that everything replies to.
    thread_id bigint NOT NULL,
    conversation_id bigint NOT NULL,
    thread_is_reply boolean GENERATED ALWAYS AS (false) STORED,
    -- With the bell. Wins over the other one.
    choice boolean,
    is_involved boolean NOT NULL,
    seen_position bigint NOT NULL CHECK (seen_position >= 0),
    CONSTRAINT a_mark_has_a_reason CHECK (is_involved OR choice IS NOT NULL),
    PRIMARY KEY (workspace_id, thread_id, member_id),
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, conversation_id, thread_id, thread_is_reply)
        REFERENCES messages (workspace_id, conversation_id, id, is_reply) ON DELETE CASCADE
);

CREATE INDEX threads_of_member ON thread_marks (workspace_id, member_id, conversation_id);


-- Answers and events

ALTER TABLE commands
    DROP CONSTRAINT commands_refused_reason_check,
    ADD CONSTRAINT commands_refused_reason_check
        CHECK (refused_reason IN ('unavailable', 'invalid', 'unsupported', 'taken', 'full')),
    -- A list of `Replaced` of the protocol, if there were any.
    ADD COLUMN replaced jsonb,
    ADD CONSTRAINT only_an_accepted_one_replaces CHECK (
        replaced IS NULL OR refused_reason IS NULL AND jsonb_typeof(replaced) = 'array'
    );

-- `thread_mark` names the message that the thread belongs to, `pin` and `saved`
-- the message, `emoji` the emoji.
ALTER TABLE events
    DROP CONSTRAINT events_kind_check,
    DROP CONSTRAINT events_check3,
    ADD CONSTRAINT events_kind_check CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'thread_mark', 'pin',
        'saved', 'emoji', 'project', 'task', 'access'
    )),
    ADD CONSTRAINT only_personal_ones_name_a_member CHECK (
        (kind IN ('read_mark', 'thread_mark', 'saved', 'access')) = (member_id IS NOT NULL)
    );
