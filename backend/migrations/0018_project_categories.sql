-- The kind of work that a project is. Section 112 of docs/ARCHITECTURE.md.

ALTER TABLE projects
    -- As long as in `limits` of the protocol. Empty without one.
    ADD COLUMN category text NOT NULL DEFAULT '' CHECK (char_length(category) <= 40);
