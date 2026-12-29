-- Documents of channels and projects. Sections 89 to 94 of docs/ARCHITECTURE.md.

CREATE TABLE docs (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    -- What it belongs to, for good. Only ever a channel.
    conversation_id bigint,
    project_id bigint,
    author_id bigint NOT NULL,
    -- The version of now. Those before it are in `doc_versions`.
    number integer NOT NULL DEFAULT 1 CHECK (number > 0),
    -- As long as in `limits` of the protocol, like every text below.
    title text NOT NULL CHECK (char_length(title) <= 200),
    body text NOT NULL CHECK (char_length(body) <= 100000),
    written_by bigint NOT NULL,
    from_at timestamptz NOT NULL,
    written_at timestamptz NOT NULL,
    -- When the version was made that this one brought back.
    restored_at timestamptz,
    deleted_at timestamptz,
    -- What its living comments need over the wire. Triggers count it.
    parts_bytes bigint NOT NULL DEFAULT 0 CHECK (parts_bytes >= 0),
    held_bytes integer NOT NULL
        GENERATED ALWAYS AS (1000 + wire_bytes(title) + wire_bytes(body)) STORED,
    CONSTRAINT a_doc_has_one_home CHECK (num_nonnulls(conversation_id, project_id) = 1),
    CONSTRAINT a_sitting_ends_after_it_begins CHECK (from_at <= written_at),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversations (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, author_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, written_by) REFERENCES members (workspace_id, id)
);

CREATE INDEX docs_of_conversation ON docs (workspace_id, conversation_id)
    WHERE conversation_id IS NOT NULL;
CREATE INDEX docs_of_project ON docs (workspace_id, project_id) WHERE project_id IS NOT NULL;
CREATE INDEX deleted_docs ON docs (deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE doc_versions (
    workspace_id bigint NOT NULL,
    doc_id bigint NOT NULL,
    number integer NOT NULL CHECK (number > 0),
    title text NOT NULL,
    body text NOT NULL,
    written_by bigint NOT NULL,
    from_at timestamptz NOT NULL,
    written_at timestamptz NOT NULL,
    restored_at timestamptz,
    PRIMARY KEY (workspace_id, doc_id, number),
    FOREIGN KEY (workspace_id, doc_id) REFERENCES docs (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, written_by) REFERENCES members (workspace_id, id)
);

CREATE TABLE doc_comments (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    doc_id bigint NOT NULL,
    author_id bigint NOT NULL,
    said_at timestamptz NOT NULL,
    body text NOT NULL CHECK (body <> '' AND char_length(body) <= 20000),
    -- What its line said when it was last there. Nothing for the whole document.
    passage text CHECK (char_length(passage) <= 2000),
    -- Where the line is, among the parts of the text, from 0.
    part integer CHECK (part >= 0),
    resolved_by bigint,
    deleted_at timestamptz,
    answers_bytes bigint NOT NULL DEFAULT 0 CHECK (answers_bytes >= 0),
    CONSTRAINT only_a_line_has_a_place CHECK (part IS NULL OR passage IS NOT NULL),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, doc_id, id),
    FOREIGN KEY (workspace_id, doc_id) REFERENCES docs (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, author_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, resolved_by) REFERENCES members (workspace_id, id)
);

CREATE INDEX deleted_doc_comments ON doc_comments (deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE doc_answers (
    workspace_id bigint NOT NULL,
    comment_id bigint NOT NULL,
    place integer NOT NULL CHECK (place > 0),
    author_id bigint NOT NULL,
    said_at timestamptz NOT NULL,
    body text NOT NULL CHECK (body <> '' AND char_length(body) <= 20000),
    PRIMARY KEY (workspace_id, comment_id, place),
    FOREIGN KEY (workspace_id, comment_id) REFERENCES doc_comments (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, author_id) REFERENCES members (workspace_id, id)
);


-- What they take of a snapshot, as section 62 says. A document of a channel
-- counts for everyone, also in a private channel.

CREATE FUNCTION count_doc_answers() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE doc_comments SET answers_bytes = answers_bytes + 200 + wire_bytes(NEW.body)
    WHERE workspace_id = NEW.workspace_id AND id = NEW.comment_id;
    RETURN NULL;
END
$$;

CREATE TRIGGER count AFTER INSERT ON doc_answers
    FOR EACH ROW EXECUTE FUNCTION count_doc_answers();

CREATE FUNCTION doc_comment_bytes(it doc_comments) RETURNS bigint
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    RETURN CASE WHEN it.id IS NULL OR it.deleted_at IS NOT NULL THEN 0
        ELSE 400 + wire_bytes(it.body) + coalesce(wire_bytes(it.passage), 0) + it.answers_bytes
    END;

CREATE FUNCTION count_doc_comments() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    bytes bigint := doc_comment_bytes(NEW) - doc_comment_bytes(OLD);
BEGIN
    IF bytes <> 0 THEN
        -- Without a row the whole document is going.
        UPDATE docs SET parts_bytes = parts_bytes + bytes
        WHERE workspace_id = coalesce(NEW.workspace_id, OLD.workspace_id)
            AND id = coalesce(NEW.doc_id, OLD.doc_id);
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER count AFTER INSERT OR UPDATE OR DELETE ON doc_comments
    FOR EACH ROW EXECUTE FUNCTION count_doc_comments();

CREATE FUNCTION count_docs() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    place bigint := coalesce(NEW.workspace_id, OLD.workspace_id);
    project bigint := coalesce(NEW.project_id, OLD.project_id);
    keeper bigint := 0;
    bytes bigint := 0;
BEGIN
    IF project IS NOT NULL THEN
        SELECT coalesce(keeper_id, 0) INTO keeper FROM projects
        WHERE workspace_id = place AND id = project;
        IF NOT FOUND THEN
            RETURN NULL;
        END IF;
    END IF;
    IF TG_OP <> 'INSERT' AND OLD.deleted_at IS NULL THEN
        bytes := bytes - OLD.held_bytes - OLD.parts_bytes;
    END IF;
    IF TG_OP <> 'DELETE' AND NEW.deleted_at IS NULL THEN
        bytes := bytes + NEW.held_bytes + NEW.parts_bytes;
    END IF;
    PERFORM hold(place, keeper, bytes);
    RETURN NULL;
END
$$;

CREATE TRIGGER count AFTER INSERT OR UPDATE OR DELETE ON docs
    FOR EACH ROW EXECUTE FUNCTION count_docs();


-- Messages that show one

ALTER TABLE messages
    ADD COLUMN doc_id bigint,
    ADD COLUMN shares_doc boolean NOT NULL DEFAULT false,
    -- What it was called when it was shared.
    ADD COLUMN shared_doc_title text,
    DROP CONSTRAINT a_message_says_something,
    DROP CONSTRAINT an_empty_one_holds_nothing,
    ADD CONSTRAINT a_message_says_something CHECK (
        body <> '' OR file_names <> '' OR quote_author_id IS NOT NULL OR emptied_at IS NOT NULL
        OR line IS NOT NULL OR shares_task OR asks_approval OR shares_doc
    ),
    ADD CONSTRAINT an_empty_one_holds_nothing CHECK (
        emptied_at IS NULL
        OR deleted_at IS NOT NULL AND body = '' AND file_names = '' AND quote_author_id IS NULL
            AND task_id IS NULL AND NOT shares_task AND NOT asks_approval AND NOT shares_doc
    ),
    ADD CONSTRAINT a_line_shows_no_doc CHECK (line IS NULL OR NOT shares_doc),
    ADD CONSTRAINT one_thing_is_shared CHECK (NOT (shares_doc AND shares_task)),
    -- Once the document is gone for good, so is its name.
    ADD CONSTRAINT a_shared_doc_has_a_name CHECK (
        (doc_id IS NULL) = (shared_doc_title IS NULL) AND (doc_id IS NULL OR shares_doc)
    ),
    -- Without an action, as with tasks.
    ADD FOREIGN KEY (workspace_id, doc_id) REFERENCES docs (workspace_id, id);

CREATE INDEX messages_with_doc ON messages (workspace_id, doc_id) WHERE doc_id IS NOT NULL;


-- The inbox

ALTER TABLE inbox_items
    DROP CONSTRAINT an_item_is_about_one_thing,
    DROP CONSTRAINT one_item_for_one_thing;
ALTER TABLE inbox_items
    ADD COLUMN doc_id bigint,
    ADD COLUMN doc_comment_id bigint,
    ALTER COLUMN class SET EXPRESSION AS (
        CASE
            WHEN reason IN ('mention', 'reply', 'comment', 'doc_comment') THEN 'words'
            WHEN reason IN ('due', 'overdue') THEN 'date'
            ELSE reason
        END
    );
ALTER TABLE inbox_items
    ADD CONSTRAINT an_item_is_about_one_thing CHECK (
        CASE
            WHEN reason IN ('approval', 'answered') THEN approval_id IS NOT NULL
                AND num_nonnulls(message_id, task_id, comment_id, doc_comment_id) = 0
            WHEN approval_id IS NOT NULL THEN false
            WHEN doc_comment_id IS NOT NULL THEN reason IN ('mention', 'reply', 'doc_comment')
                AND num_nonnulls(message_id, task_id, comment_id) = 0
            WHEN reason IN ('assigned', 'due', 'overdue')
                THEN task_id IS NOT NULL AND message_id IS NULL AND comment_id IS NULL
            WHEN reason = 'comment' THEN comment_id IS NOT NULL AND message_id IS NULL
            WHEN reason IN ('mention', 'reply', 'reaction')
                THEN num_nonnulls(message_id, comment_id) = 1
            ELSE false
        END
    ),
    ADD CONSTRAINT a_doc_comment_is_on_its_doc
        CHECK ((doc_id IS NULL) = (doc_comment_id IS NULL)),
    ADD CONSTRAINT one_item_for_one_thing UNIQUE NULLS NOT DISTINCT
        (workspace_id, member_id, class, message_id, task_id, comment_id, approval_id,
            doc_comment_id),
    ADD FOREIGN KEY (workspace_id, doc_id, doc_comment_id)
        REFERENCES doc_comments (workspace_id, doc_id, id) ON DELETE CASCADE;

CREATE INDEX items_of_doc ON inbox_items (workspace_id, doc_id, doc_comment_id)
    WHERE doc_id IS NOT NULL;

CREATE OR REPLACE VIEW known_items AS
SELECT i.workspace_id, i.id, i.member_id, i.reason, i.message_id, i.task_id, i.comment_id,
    i.from_id, i.at, i.raised, i.shown_at, i.later_until, i.is_read, i.is_cleared, i.for_day,
    coalesce(m.conversation_id, d.conversation_id) AS conversation_id, m.thread_id, m.position,
    coalesce(t.project_id, d.project_id) AS project_id,
    CASE
        WHEN i.message_id IS NOT NULL THEN m.deleted_at IS NULL
            AND (i.reason <> 'reaction' OR EXISTS (
                SELECT 1 FROM reactions r
                WHERE r.workspace_id = i.workspace_id AND r.message_id = i.message_id
                    AND r.member_id <> i.member_id
            ))
        WHEN i.doc_id IS NOT NULL THEN d.deleted_at IS NULL AND s.deleted_at IS NULL
        WHEN i.reason = 'answered' THEN EXISTS (
            SELECT 1 FROM approval_people a
            WHERE a.workspace_id = i.workspace_id AND a.approval_id = i.approval_id
                AND a.is_yes IS NOT NULL
        )
        -- It was their turn, so all before them said yes.
        WHEN i.approval_id IS NOT NULL THEN NOT EXISTS (
            SELECT 1 FROM approvals q
                JOIN approval_people me ON me.workspace_id = q.workspace_id
                    AND me.approval_id = q.id AND me.member_id = i.member_id
                JOIN approval_people a ON a.workspace_id = q.workspace_id
                    AND a.approval_id = q.id AND a.place < me.place
            WHERE q.workspace_id = i.workspace_id AND q.id = i.approval_id AND q.is_in_order
                AND a.is_yes IS NOT true
        )
        WHEN t.deleted_at IS NOT NULL THEN false
        WHEN i.comment_id IS NOT NULL THEN c.deleted_at IS NULL
            AND (i.reason <> 'reaction' OR EXISTS (
                SELECT 1 FROM comment_reactions r
                WHERE r.workspace_id = i.workspace_id AND r.comment_id = i.comment_id
                    AND r.member_id <> i.member_id
            ))
        WHEN i.for_day IS NOT NULL THEN t.due_on IS NOT DISTINCT FROM i.for_day
            AND t.owner_id = i.member_id AND t.finished_at IS NULL AND NOT p.is_archived
        ELSE true
    END AS is_living,
    i.approval_id, i.doc_id, i.doc_comment_id
FROM inbox_items i
    LEFT JOIN messages m ON m.workspace_id = i.workspace_id AND m.id = i.message_id
    LEFT JOIN tasks t ON t.workspace_id = i.workspace_id AND t.id = i.task_id
    LEFT JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
    LEFT JOIN comments c ON c.workspace_id = i.workspace_id AND c.id = i.comment_id
    LEFT JOIN docs d ON d.workspace_id = i.workspace_id AND d.id = i.doc_id
    LEFT JOIN doc_comments s ON s.workspace_id = i.workspace_id AND s.id = i.doc_comment_id;

ALTER TABLE events
    DROP CONSTRAINT events_kind_check,
    ADD CONSTRAINT events_kind_check CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'thread_mark', 'pin',
        'saved', 'emoji', 'project', 'task', 'tag', 'comment', 'template', 'access', 'team',
        'chat_choice', 'settings', 'section', 'saved_view', 'chat_draft', 'thread_draft',
        'task_draft', 'scheduled', 'inbox_item', 'call', 'meeting', 'approval',
        'doc', 'doc_comment'
    ));
