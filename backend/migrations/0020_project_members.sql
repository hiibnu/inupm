-- Who works on a project, and whether only they see it. Section 117 of
-- docs/ARCHITECTURE.md.

ALTER TABLE projects
    ADD COLUMN is_restricted boolean NOT NULL DEFAULT false,
    ADD CONSTRAINT a_private_project_has_no_members CHECK (keeper_id IS NULL OR NOT is_restricted);

CREATE TABLE project_members (
    workspace_id bigint NOT NULL,
    project_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- The order they came in.
    place bigint GENERATED ALWAYS AS IDENTITY,
    PRIMARY KEY (workspace_id, project_id, member_id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX project_members_by_member ON project_members (workspace_id, member_id);
