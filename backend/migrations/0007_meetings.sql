-- Meetings that people plan in a conversation, and their calls. Sections 81 to
-- 83 of docs/ARCHITECTURE.md.

CREATE TABLE meetings (
    workspace_id bigint NOT NULL,
    -- That of the line, which holds the same as the row.
    id bigint NOT NULL,
    conversation_id bigint NOT NULL,
    planned_by bigint NOT NULL,
    -- As long as in `limits` of the protocol, like the note and the minutes.
    title text NOT NULL CHECK (title <> '' AND char_length(title) <= 80),
    note text NOT NULL CHECK (char_length(note) <= 2000),
    starts_at timestamptz NOT NULL,
    ends_at timestamptz NOT NULL,
    is_cancelled boolean NOT NULL DEFAULT false,
    CONSTRAINT it_takes_whole_minutes CHECK (
        ends_at - starts_at BETWEEN interval '1 minute' AND interval '1440 minutes'
        AND extract(epoch FROM ends_at - starts_at) % 60 = 0
    ),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, conversation_id, id),
    FOREIGN KEY (workspace_id, conversation_id, id)
        REFERENCES messages (workspace_id, conversation_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, planned_by) REFERENCES members (workspace_id, id)
);

CREATE INDEX meetings_ahead ON meetings (workspace_id, conversation_id, ends_at);

-- Who is asked to come. They may have left the conversation since.
CREATE TABLE meeting_people (
    workspace_id bigint NOT NULL,
    meeting_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- Whoever planned it has the first one.
    place integer NOT NULL CHECK (place > 0),
    PRIMARY KEY (workspace_id, meeting_id, member_id),
    UNIQUE (workspace_id, meeting_id, place),
    FOREIGN KEY (workspace_id, meeting_id)
        REFERENCES meetings (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id)
);

ALTER TABLE calls
    -- The meeting that it is, in the same conversation.
    ADD COLUMN meeting_id bigint,
    ADD FOREIGN KEY (workspace_id, conversation_id, meeting_id)
        REFERENCES meetings (workspace_id, conversation_id, id),
    ADD CONSTRAINT a_meeting_never_rings
        CHECK (meeting_id IS NULL OR state IN ('running', 'talked'));

-- A conversation has one of its own, and one for each meeting.
DROP INDEX one_live_call;
CREATE UNIQUE INDEX one_live_call ON calls (workspace_id, conversation_id)
    WHERE ended_at IS NULL AND meeting_id IS NULL;
CREATE UNIQUE INDEX one_live_call_of_a_meeting ON calls (workspace_id, meeting_id)
    WHERE ended_at IS NULL AND meeting_id IS NOT NULL;

ALTER TABLE events
    DROP CONSTRAINT events_kind_check,
    ADD CONSTRAINT events_kind_check CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'thread_mark', 'pin',
        'saved', 'emoji', 'project', 'task', 'tag', 'comment', 'template', 'access', 'team',
        'chat_choice', 'settings', 'section', 'saved_view', 'chat_draft', 'thread_draft',
        'task_draft', 'scheduled', 'inbox_item', 'call', 'meeting'
    ));
