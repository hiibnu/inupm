-- Repositories at GitHub whose pushes show in a channel. Sections 107 to 110 of
-- docs/ARCHITECTURE.md.

CREATE TABLE github_hooks (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint GENERATED ALWAYS AS IDENTITY (MAXVALUE 1099511627775),
    conversation_id bigint NOT NULL,
    made_by bigint NOT NULL,
    made_at timestamptz NOT NULL DEFAULT now(),
    -- The secret is a keyed hash of this, so managers can be shown it again
    -- while a stolen backup writes into no channel.
    nonce bytea NOT NULL CHECK (octet_length(nonce) = 32),
    -- What GitHub told last, and when. As long as in `limits` of the protocol.
    repository text CHECK (repository <> '' AND char_length(repository) <= 140),
    heard_at timestamptz,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, conversation_id)
        REFERENCES conversations (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, made_by) REFERENCES members (workspace_id, id)
);

-- What was written already, so that GitHub can send it again.
CREATE TABLE github_pushes (
    workspace_id bigint NOT NULL,
    hook_id bigint NOT NULL,
    -- Of everything that GitHub sent.
    body_hash hash NOT NULL,
    at timestamptz NOT NULL,
    PRIMARY KEY (workspace_id, hook_id, body_hash),
    FOREIGN KEY (workspace_id, hook_id)
        REFERENCES github_hooks (workspace_id, id) ON DELETE CASCADE
);

CREATE INDEX old_github_pushes ON github_pushes (at);
