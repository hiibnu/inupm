-- Rooms that planned meetings take, one meeting at a time. Section 111 of
-- docs/ARCHITECTURE.md.

CREATE TABLE meeting_rooms (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    -- As long as in `limits` of the protocol.
    name text NOT NULL CHECK (name <> '' AND char_length(name) <= 40),
    deleted_at timestamptz,
    PRIMARY KEY (workspace_id, id)
);

CREATE UNIQUE INDEX one_room_with_a_name ON meeting_rooms (workspace_id, folded(name))
    WHERE deleted_at IS NULL;
CREATE INDEX rooms_to_forget ON meeting_rooms (deleted_at) WHERE deleted_at IS NOT NULL;

ALTER TABLE meetings
    -- Also a deleted one, which can return with its meetings.
    ADD COLUMN room_id bigint,
    ADD FOREIGN KEY (workspace_id, room_id)
        REFERENCES meeting_rooms (workspace_id, id) ON DELETE SET NULL (room_id);

-- Also finds the meetings of a room that is forgotten.
CREATE INDEX meetings_in_a_room ON meetings (workspace_id, room_id, ends_at)
    WHERE room_id IS NOT NULL;

ALTER TABLE events
    DROP CONSTRAINT events_kind_check,
    ADD CONSTRAINT events_kind_check CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'thread_mark', 'pin',
        'saved', 'emoji', 'project', 'task', 'tag', 'comment', 'template', 'access', 'team',
        'chat_choice', 'settings', 'section', 'saved_view', 'chat_draft', 'thread_draft',
        'task_draft', 'scheduled', 'inbox_item', 'call', 'meeting', 'approval',
        'doc', 'doc_comment', 'goal', 'check_in', 'rule', 'meeting_room'
    ));
