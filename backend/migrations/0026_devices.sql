-- What a session is on, so that people recognise a device that they lost. Section
-- 121 of docs/ARCHITECTURE.md. Nothing says when it was last used.

ALTER TABLE sessions
    ADD COLUMN system text CHECK (system IN ('macos', 'windows', 'linux')),
    -- As long as in `limits` of the protocol.
    ADD COLUMN device_name text CHECK (char_length(device_name) BETWEEN 1 AND 80);
