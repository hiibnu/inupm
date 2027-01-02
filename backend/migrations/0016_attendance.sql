-- When people began, paused, and ended their work. Section 114 of
-- docs/ARCHITECTURE.md. Each row goes after the days that its member can see.

CREATE TABLE attendance_marks (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint GENERATED ALWAYS AS IDENTITY,
    member_id bigint NOT NULL,
    -- In the time zone that the workspace had then.
    day date NOT NULL,
    at timestamptz NOT NULL,
    state text NOT NULL CHECK (state IN ('working', 'break', 'outside', 'off')),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX attendance_by_member ON attendance_marks (workspace_id, member_id, day);
CREATE INDEX attendance_by_day ON attendance_marks (day, workspace_id);
