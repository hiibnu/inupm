-- Who a project is for, when it should be done, and how it goes. Section 112 of
-- docs/ARCHITECTURE.md.

ALTER TABLE projects
    -- As long as in `limits` of the protocol. Empty without one.
    ADD COLUMN client text NOT NULL DEFAULT '' CHECK (char_length(client) <= 80),
    ADD COLUMN deadline date,
    ADD COLUMN health text CHECK (health IN ('on_track', 'at_risk', 'behind'));
