-- Deals that a company wants to win, and who sees them. Section 115 of
-- docs/ARCHITECTURE.md.

-- Owners and admins see them without it, and a guest never does.
ALTER TABLE members ADD COLUMN sees_sales boolean NOT NULL DEFAULT false;

CREATE TABLE deals (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL,
    -- As long as in `limits` of the protocol.
    client text NOT NULL CHECK (char_length(client) BETWEEN 1 AND 80),
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 120),
    value bigint NOT NULL CHECK (value BETWEEN 0 AND 1000000000000),
    stage text NOT NULL CHECK (stage IN ('lead', 'proposal', 'negotiation', 'won', 'lost')),
    owner_id bigint NOT NULL,
    -- Since when it is in this stage.
    since timestamptz NOT NULL,
    deleted_at timestamptz,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, owner_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX deals_deleted ON deals (workspace_id, deleted_at) WHERE deleted_at IS NOT NULL;

-- One about a member can name the only person who hears of it, as one about a
-- task can: that they see the deals is only for them.
ALTER TABLE events
    DROP CONSTRAINT only_personal_ones_name_a_member,
    ADD CONSTRAINT only_personal_ones_name_a_member CHECK (
        kind IN ('task', 'member') OR (kind IN (
            'read_mark', 'thread_mark', 'saved', 'access', 'chat_choice', 'settings', 'section',
            'saved_view', 'chat_draft', 'thread_draft', 'task_draft', 'scheduled', 'inbox_item',
            'approval'
        )) = (member_id IS NOT NULL)
    );
