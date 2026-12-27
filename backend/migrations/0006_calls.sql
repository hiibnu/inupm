-- Calls. Who is in one is decided here, and LiveKit only carries sound and
-- picture. Sections 71 to 79 of docs/ARCHITECTURE.md.

-- The line about a call names it, and the replies to that line are its chat. It
-- is the only line that has any.
ALTER TABLE messages
    DROP CONSTRAINT a_line_is_only_a_line,
    ADD CONSTRAINT a_line_is_only_a_line CHECK (
        line IS NULL
        OR thread_id IS NULL AND quote_author_id IS NULL AND file_names = ''
            AND deleted_at IS NULL AND task_id IS NULL AND NOT shares_task
            AND (reply_count = 0 OR line ->> 'line' = 'call')
    );

CREATE TABLE calls (
    workspace_id bigint NOT NULL,
    -- That of the line.
    id bigint NOT NULL,
    conversation_id bigint NOT NULL,
    begun_by bigint NOT NULL,
    -- Names the room at LiveKit. Only whoever has a token knows it.
    room bytea NOT NULL UNIQUE CHECK (octet_length(room) = 16),
    -- As in `CallState` of the protocol.
    state text NOT NULL
        CHECK (state IN ('ringing', 'running', 'talked', 'unanswered', 'declined')),
    begun_at timestamptz NOT NULL,
    -- Since when people could talk.
    running_at timestamptz,
    ended_at timestamptz,
    CONSTRAINT it_ends_when_it_is_over
        CHECK ((ended_at IS NULL) = (state IN ('ringing', 'running'))),
    CONSTRAINT people_talk_once_it_runs
        CHECK ((running_at IS NOT NULL) = (state IN ('running', 'talked'))),
    CHECK (running_at >= begun_at),
    CHECK (ended_at >= coalesce(running_at, begun_at)),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, conversation_id, id)
        REFERENCES messages (workspace_id, conversation_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, begun_by) REFERENCES members (workspace_id, id)
);

-- Whoever starts a second one joins the first.
CREATE UNIQUE INDEX one_live_call ON calls (workspace_id, conversation_id)
    WHERE ended_at IS NULL;

-- Everyone who was ever in a call, with their last stay in it.
CREATE TABLE call_people (
    workspace_id bigint NOT NULL,
    call_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- `CallSeat::stay` of the protocol. Another one each time that they join, so
    -- that a token for an earlier one is worth nothing.
    stay bigint NOT NULL CHECK (stay > 0 AND stay < 36028797018963968),
    -- The device. When its session ends, so does the stay.
    session_id bigint REFERENCES sessions (id) ON DELETE SET NULL,
    first_at timestamptz NOT NULL,
    came_at timestamptz NOT NULL,
    left_at timestamptz,
    -- Since when LiveKit has them, in this stay.
    heard_at timestamptz,
    -- Since when it does not have them any more. They may come back for a while.
    missing_at timestamptz,
    CHECK (came_at >= first_at),
    CHECK (left_at >= came_at),
    CONSTRAINT only_who_was_there_is_missing
        CHECK (missing_at IS NULL OR heard_at IS NOT NULL),
    PRIMARY KEY (workspace_id, call_id, member_id),
    UNIQUE (workspace_id, stay),
    FOREIGN KEY (workspace_id, call_id) REFERENCES calls (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id)
);

-- Nobody is in two calls, or in one with two devices.
CREATE UNIQUE INDEX one_call_each ON call_people (workspace_id, member_id)
    WHERE left_at IS NULL;
-- For ending what a session began, and for deleting sessions.
CREATE INDEX calls_of_session ON call_people (session_id) WHERE session_id IS NOT NULL;

-- A call lives exactly as long as somebody is in it. While it rings that is the
-- one who calls.
CREATE FUNCTION keep_calls() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    which bigint;
BEGIN
    IF TG_TABLE_NAME = 'calls' THEN
        which := NEW.id;
    ELSE
        which := NEW.call_id;
    END IF;
    IF EXISTS (
        SELECT 1 FROM calls c
        WHERE c.workspace_id = NEW.workspace_id AND c.id = which
            AND (c.ended_at IS NULL) <> EXISTS (
                SELECT 1 FROM call_people p
                WHERE p.workspace_id = c.workspace_id AND p.call_id = c.id AND p.left_at IS NULL
            )
    ) THEN
        RAISE check_violation USING CONSTRAINT = 'keep_calls',
            MESSAGE = 'a call lives as long as somebody is in it';
    END IF;
    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER keep_calls AFTER INSERT OR UPDATE OF ended_at ON calls
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION keep_calls();
CREATE CONSTRAINT TRIGGER keep_calls AFTER INSERT OR UPDATE OF left_at ON call_people
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION keep_calls();

-- Nobody rings forever. The job is there exactly while the call rings.
ALTER TABLE jobs
    DROP CONSTRAINT jobs_kind_check,
    ADD CONSTRAINT jobs_kind_check
        CHECK (kind IN ('send', 'wake', 'quiet', 'dates', 'ring'));

CREATE FUNCTION keep_ringing() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM set_job(OLD.workspace_id, 'ring', OLD.id, NULL);
    ELSE
        -- `CALL_RINGS` of the protocol.
        PERFORM set_job(NEW.workspace_id, 'ring', NEW.id, CASE
            WHEN NEW.state = 'ringing' THEN NEW.begun_at + interval '30 seconds'
        END);
    END IF;
    RETURN NULL;
END;
$$;

CREATE TRIGGER keep_ringing AFTER INSERT OR DELETE OR UPDATE OF state ON calls
    FOR EACH ROW EXECUTE FUNCTION keep_ringing();

ALTER TABLE events
    DROP CONSTRAINT events_kind_check,
    ADD CONSTRAINT events_kind_check CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'thread_mark', 'pin',
        'saved', 'emoji', 'project', 'task', 'tag', 'comment', 'template', 'access', 'team',
        'chat_choice', 'settings', 'section', 'saved_view', 'chat_draft', 'thread_draft',
        'task_draft', 'scheduled', 'inbox_item', 'call'
    ));
