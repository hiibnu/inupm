-- Files that go with a request for approval. Section 120 of docs/ARCHITECTURE.md.

CREATE TABLE approval_files (
    workspace_id bigint NOT NULL,
    approval_id bigint NOT NULL,
    file_id bigint NOT NULL,
    file_use text GENERATED ALWAYS AS ('task') STORED,
    place smallint NOT NULL CHECK (place BETWEEN 0 AND 9),
    PRIMARY KEY (workspace_id, approval_id, place),
    CONSTRAINT one_request_for_a_file UNIQUE (workspace_id, file_id),
    FOREIGN KEY (workspace_id, approval_id)
        REFERENCES approvals (workspace_id, id) ON DELETE CASCADE,
    -- Without a cascade: a file that a request holds cannot go.
    FOREIGN KEY (workspace_id, file_id, file_use) REFERENCES files (workspace_id, id, ready_for)
);
