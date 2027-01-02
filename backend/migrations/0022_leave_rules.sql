-- Holidays, and annual leave that differs from person to person. Section 119 of
-- docs/ARCHITECTURE.md.

CREATE TABLE holidays (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    -- As `Day` of the protocol counts them.
    day integer NOT NULL CHECK (day BETWEEN 0 AND 100000),
    -- As long as in `limits` of the protocol.
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    PRIMARY KEY (workspace_id, day)
);

-- Nothing means as many days as everybody else.
ALTER TABLE members ADD COLUMN leave_quota integer CHECK (leave_quota BETWEEN 0 AND 366);
