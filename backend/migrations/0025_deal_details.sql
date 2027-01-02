-- Whom to speak to about a deal, and the project that came of it. Section 115 of
-- docs/ARCHITECTURE.md.

ALTER TABLE deals
    -- As long as in `limits` of the protocol.
    ADD COLUMN contact text NOT NULL DEFAULT '' CHECK (char_length(contact) <= 80),
    ADD COLUMN project_id bigint,
    ADD CONSTRAINT deals_project FOREIGN KEY (workspace_id, project_id)
        REFERENCES projects (workspace_id, id);
