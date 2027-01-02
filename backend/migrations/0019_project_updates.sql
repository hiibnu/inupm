-- What people say from time to time about how a project goes. Section 116 of
-- docs/ARCHITECTURE.md.

CREATE TABLE project_updates (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL,
    project_id bigint NOT NULL,
    by_id bigint NOT NULL,
    said_at timestamptz NOT NULL,
    health text NOT NULL CHECK (health IN ('on_track', 'at_risk', 'behind')),
    -- As long as in `limits` of the protocol.
    note text NOT NULL CHECK (char_length(note) BETWEEN 1 AND 2000),
    deleted_at timestamptz,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id),
    FOREIGN KEY (workspace_id, by_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX project_updates_by_time ON project_updates (workspace_id, project_id, said_at, id)
    WHERE deleted_at IS NULL;
CREATE INDEX project_updates_deleted ON project_updates (workspace_id, deleted_at)
    WHERE deleted_at IS NOT NULL;
