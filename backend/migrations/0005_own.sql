-- What waits for one person: their inbox, messages that go out later, teams that
-- call them, and everything that they set up for themselves. Sections 48 to 62 of
-- docs/ARCHITECTURE.md.


-- Teams

CREATE TABLE teams (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    name text NOT NULL,
    deleted_at timestamptz,
    CONSTRAINT a_team_has_a_name CHECK (length(name) BETWEEN 1 AND 60 AND name !~ '\s'),
    PRIMARY KEY (workspace_id, id)
);

CREATE UNIQUE INDEX one_team_with_a_name ON teams (workspace_id, folded(name))
    WHERE deleted_at IS NULL;
CREATE INDEX teams_to_forget ON teams (deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE team_members (
    workspace_id bigint NOT NULL,
    team_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- The order they came in.
    place bigint GENERATED ALWAYS AS IDENTITY,
    PRIMARY KEY (workspace_id, team_id, member_id),
    FOREIGN KEY (workspace_id, team_id) REFERENCES teams (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id)
);


-- What a member sets up for themselves. Nobody else is ever told any of it, and
-- nothing here says when someone did something.

CREATE TABLE member_settings (
    workspace_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- Chosen by hand. A job takes it away when it is over, so whoever has one is
    -- quiet.
    quiet_until timestamptz,
    -- `QuietHours` of the protocol, by the clock of the workspace.
    quiet_days smallint CHECK (quiet_days BETWEEN 1 AND 127),
    quiet_from smallint CHECK (quiet_from BETWEEN 0 AND 1439),
    quiet_to smallint CHECK (quiet_to BETWEEN 0 AND 1439),
    skipped_until timestamptz,
    -- Conversations. Also those that are out of sight, which come back in their
    -- place.
    rows bigint[] NOT NULL DEFAULT '{}',
    -- A list of `ShelfOrder` of the protocol.
    orders jsonb NOT NULL DEFAULT '[]',
    CONSTRAINT quiet_hours_are_whole
        CHECK (num_nonnulls(quiet_days, quiet_from, quiet_to) IN (0, 3)),
    CONSTRAINT rows_are_not_endless
        CHECK (cardinality(rows) <= 5000 AND array_position(rows, NULL) IS NULL),
    CONSTRAINT orders_are_a_list
        CHECK (jsonb_typeof(orders) = 'array' AND jsonb_array_length(orders) <= 60),
    PRIMARY KEY (workspace_id, member_id),
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id) ON DELETE CASCADE
);

CREATE TABLE keywords (
    workspace_id bigint NOT NULL,
    member_id bigint NOT NULL,
    word text NOT NULL,
    place integer NOT NULL CHECK (place >= 0),
    CONSTRAINT a_keyword_is_short
        CHECK (length(word) BETWEEN 1 AND 40 AND word = btrim(word)),
    -- Checked at the end of a statement, so that one can move all of them.
    UNIQUE (workspace_id, member_id, place) DEFERRABLE INITIALLY IMMEDIATE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX one_keyword_of_a_kind ON keywords (workspace_id, member_id, folded(word));

CREATE TABLE sections (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    member_id bigint NOT NULL,
    name text NOT NULL,
    rank bigint NOT NULL,
    deleted_at timestamptz,
    CONSTRAINT a_section_has_a_name
        CHECK (length(name) BETWEEN 1 AND 40 AND name = btrim(name)),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, member_id, id),
    UNIQUE (workspace_id, member_id, rank) DEFERRABLE INITIALLY IMMEDIATE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX one_section_with_a_name ON sections (workspace_id, member_id, folded(name))
    WHERE deleted_at IS NULL;
CREATE INDEX sections_to_forget ON sections (deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE chat_choices (
    workspace_id bigint NOT NULL,
    member_id bigint NOT NULL,
    conversation_id bigint NOT NULL,
    is_starred boolean NOT NULL DEFAULT false,
    -- May be deleted. Then it counts again as soon as it is back.
    section_id bigint,
    attention text NOT NULL DEFAULT 'all' CHECK (attention IN ('all', 'mentions', 'nothing')),
    muted_until timestamptz,
    -- Since when the hourly cleaning finds the member without sight of it.
    unseen_at timestamptz,
    PRIMARY KEY (workspace_id, member_id, conversation_id),
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversations (workspace_id, id)
        ON DELETE CASCADE,
    CONSTRAINT only_a_section_of_their_own FOREIGN KEY (workspace_id, member_id, section_id)
        REFERENCES sections (workspace_id, member_id, id) ON DELETE SET NULL (section_id)
);

CREATE INDEX choices_of_section ON chat_choices (workspace_id, member_id, section_id)
    WHERE section_id IS NOT NULL;

CREATE TABLE saved_views (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    member_id bigint NOT NULL,
    -- Neither of them for the page with their own tasks.
    project_id bigint,
    conversation_id bigint,
    name text NOT NULL,
    setup text NOT NULL,
    deleted_at timestamptz,
    unseen_at timestamptz,
    CONSTRAINT a_view_is_in_one_place CHECK (num_nonnulls(project_id, conversation_id) <= 1),
    CONSTRAINT a_view_has_a_name CHECK (length(name) BETWEEN 1 AND 32 AND name = btrim(name)),
    CONSTRAINT a_view_shows_something CHECK (length(setup) BETWEEN 1 AND 4000),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversations (workspace_id, id)
        ON DELETE CASCADE
);

CREATE UNIQUE INDEX one_view_with_a_name ON saved_views
    (workspace_id, member_id, coalesce(project_id, 0), coalesce(conversation_id, 0), folded(name))
    WHERE deleted_at IS NULL;
CREATE INDEX views_to_forget ON saved_views (deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE drafts (
    workspace_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- `DraftPlace` of the protocol. The message is the one that is replied to.
    conversation_id bigint,
    thread_id bigint,
    task_id bigint,
    -- The number of the batch that wrote it last.
    version bigint NOT NULL CHECK (version > 0),
    body text NOT NULL CHECK (length(body) <= 20000),
    -- By the clock of the device. Compared with that of another one, and gone with
    -- the draft.
    written_at timestamptz NOT NULL,
    -- A list of `OtherWords` of the protocol.
    others jsonb NOT NULL DEFAULT '[]',
    unseen_at timestamptz,
    CONSTRAINT a_draft_is_in_one_place
        CHECK (num_nonnulls(conversation_id, thread_id, task_id) = 1),
    CONSTRAINT others_are_few
        CHECK (jsonb_typeof(others) = 'array' AND jsonb_array_length(others) <= 5),
    CONSTRAINT a_draft_says_something CHECK (body <> '' OR others <> '[]'),
    CONSTRAINT one_draft_in_a_place
        UNIQUE NULLS NOT DISTINCT (workspace_id, member_id, conversation_id, thread_id, task_id),
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversations (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, thread_id) REFERENCES messages (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE
);

CREATE INDEX drafts_in_thread ON drafts (workspace_id, thread_id) WHERE thread_id IS NOT NULL;
CREATE INDEX drafts_on_task ON drafts (workspace_id, task_id) WHERE task_id IS NOT NULL;


-- Messages that go out later

CREATE TABLE scheduled_messages (
    workspace_id bigint NOT NULL,
    -- The one that the message will have. So it can be sent only once.
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    author_id bigint NOT NULL,
    conversation_id bigint NOT NULL,
    -- These two may be gone for good when the time comes. Without a reference,
    -- because the words must stay until the author got them back.
    thread_id bigint,
    task_id bigint,
    echo_id bigint CHECK (echo_id > 0 AND echo_id < 36028797018963968),
    body text NOT NULL CHECK (length(body) <= 20000),
    send_at timestamptz NOT NULL,
    -- `SendProblem` of the protocol.
    problem text CHECK (problem IN ('closed', 'gone')),
    deleted_at timestamptz,
    CONSTRAINT only_a_waiting_reply_is_echoed CHECK (echo_id IS NULL OR thread_id IS NOT NULL),
    CONSTRAINT a_waiting_echo_has_its_own_name CHECK (echo_id <> id),
    PRIMARY KEY (workspace_id, id),
    CONSTRAINT one_waiting_message_for_an_echo UNIQUE (workspace_id, echo_id),
    FOREIGN KEY (workspace_id, author_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversations (workspace_id, id)
);

CREATE INDEX scheduled_by_author ON scheduled_messages (workspace_id, author_id, send_at, id);
CREATE INDEX scheduled_to_forget ON scheduled_messages (deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE scheduled_files (
    workspace_id bigint NOT NULL,
    scheduled_id bigint NOT NULL,
    file_id bigint NOT NULL,
    file_use text GENERATED ALWAYS AS ('message') STORED,
    place smallint NOT NULL CHECK (place BETWEEN 0 AND 9),
    PRIMARY KEY (workspace_id, scheduled_id, place),
    CONSTRAINT one_waiting_message_for_a_file UNIQUE (workspace_id, file_id),
    FOREIGN KEY (workspace_id, scheduled_id) REFERENCES scheduled_messages (workspace_id, id)
        ON DELETE CASCADE,
    -- Without a cascade: a file that waits with its message cannot go.
    FOREIGN KEY (workspace_id, file_id, file_use) REFERENCES files (workspace_id, id, ready_for)
);

-- A message and one that waits never have the same ID or the same file, so the
-- moment of sending cannot fail because of either.
CREATE FUNCTION keep_waiting_apart() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    is_taken boolean;
BEGIN
    CASE TG_TABLE_NAME
        WHEN 'messages' THEN
            is_taken := EXISTS (
                SELECT 1 FROM scheduled_messages
                WHERE workspace_id = NEW.workspace_id AND id = NEW.id
            ) OR EXISTS (
                SELECT 1 FROM scheduled_messages
                WHERE workspace_id = NEW.workspace_id AND echo_id = NEW.id
            );
        WHEN 'scheduled_messages' THEN
            is_taken := EXISTS (
                SELECT 1 FROM messages
                WHERE workspace_id = NEW.workspace_id AND id IN (NEW.id, NEW.echo_id)
            ) OR EXISTS (
                SELECT 1 FROM scheduled_messages
                WHERE workspace_id = NEW.workspace_id AND id = NEW.echo_id
            ) OR EXISTS (
                SELECT 1 FROM scheduled_messages
                WHERE workspace_id = NEW.workspace_id AND echo_id = NEW.id
            );
        WHEN 'message_files' THEN
            is_taken := EXISTS (
                SELECT 1 FROM scheduled_files
                WHERE workspace_id = NEW.workspace_id AND file_id = NEW.file_id
            );
        WHEN 'scheduled_files' THEN
            is_taken := EXISTS (
                SELECT 1 FROM message_files
                WHERE workspace_id = NEW.workspace_id AND file_id = NEW.file_id
            );
    END CASE;
    IF is_taken THEN
        RAISE EXCEPTION 'a message that waits has it already, or one that was sent'
            USING ERRCODE = 'unique_violation', CONSTRAINT = 'keep_waiting_apart';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER keep_waiting_apart BEFORE INSERT ON messages
    FOR EACH ROW EXECUTE FUNCTION keep_waiting_apart();
CREATE TRIGGER keep_waiting_apart BEFORE INSERT ON scheduled_messages
    FOR EACH ROW EXECUTE FUNCTION keep_waiting_apart();
CREATE TRIGGER keep_waiting_apart BEFORE INSERT ON message_files
    FOR EACH ROW EXECUTE FUNCTION keep_waiting_apart();
CREATE TRIGGER keep_waiting_apart BEFORE INSERT ON scheduled_files
    FOR EACH ROW EXECUTE FUNCTION keep_waiting_apart();


-- The inbox

CREATE TABLE inbox_items (
    workspace_id bigint NOT NULL,
    id bigint GENERATED ALWAYS AS IDENTITY (MAXVALUE 36028797018963967),
    member_id bigint NOT NULL,
    reason text NOT NULL,
    -- Those that are never there twice for the same thing.
    class text NOT NULL GENERATED ALWAYS AS (
        CASE
            WHEN reason IN ('mention', 'reply', 'comment') THEN 'words'
            WHEN reason IN ('due', 'overdue') THEN 'date'
            ELSE reason
        END
    ) STORED,
    message_id bigint,
    task_id bigint,
    comment_id bigint,
    from_id bigint NOT NULL,
    at timestamptz NOT NULL,
    -- The number of the batch that brought it up last as something new.
    raised bigint NOT NULL CHECK (raised > 0),
    shown_at timestamptz NOT NULL,
    later_until timestamptz,
    is_read boolean NOT NULL DEFAULT false,
    is_cleared boolean NOT NULL DEFAULT false,
    -- The date of the task that it is about. It counts only as long as the task
    -- has it.
    for_day date,
    CONSTRAINT an_item_is_about_one_thing CHECK (
        CASE
            WHEN reason IN ('assigned', 'due', 'overdue')
                THEN task_id IS NOT NULL AND message_id IS NULL AND comment_id IS NULL
            WHEN reason = 'comment' THEN comment_id IS NOT NULL AND message_id IS NULL
            WHEN reason IN ('mention', 'reply', 'reaction')
                THEN num_nonnulls(message_id, comment_id) = 1
            ELSE false
        END
    ),
    CONSTRAINT a_comment_is_on_its_task CHECK (comment_id IS NULL OR task_id IS NOT NULL),
    CONSTRAINT a_message_is_on_no_task CHECK (message_id IS NULL OR task_id IS NULL),
    CONSTRAINT only_dates_are_for_a_day
        CHECK ((reason IN ('due', 'overdue')) = (for_day IS NOT NULL)),
    CONSTRAINT nobody_tells_themselves
        CHECK ((reason IN ('due', 'overdue')) = (from_id = member_id)),
    PRIMARY KEY (workspace_id, id),
    CONSTRAINT one_item_for_one_thing UNIQUE NULLS NOT DISTINCT
        (workspace_id, member_id, class, message_id, task_id, comment_id),
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, from_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, message_id) REFERENCES messages (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, task_id, comment_id) REFERENCES comments (workspace_id, task_id, id)
        ON DELETE CASCADE
);

CREATE INDEX inbox_of_member ON inbox_items (workspace_id, member_id, shown_at DESC, id DESC);
CREATE INDEX unread_items ON inbox_items (workspace_id, member_id)
    WHERE NOT is_read AND NOT is_cleared;
CREATE INDEX items_of_message ON inbox_items (workspace_id, message_id)
    WHERE message_id IS NOT NULL;
CREATE INDEX items_of_task ON inbox_items (workspace_id, task_id) WHERE task_id IS NOT NULL;
CREATE INDEX items_to_forget ON inbox_items (shown_at);

-- Every item with where its source is now, and whether it is a record: a source
-- that is deleted, a reaction that was taken back, and a date that passed on to
-- someone or something else hide it. The only place that knows this rule. Who sees
-- the source is asked elsewhere.
CREATE VIEW known_items AS
SELECT i.workspace_id, i.id, i.member_id, i.reason, i.message_id, i.task_id, i.comment_id,
    i.from_id, i.at, i.raised, i.shown_at, i.later_until, i.is_read, i.is_cleared, i.for_day,
    m.conversation_id, m.thread_id, m.position, t.project_id,
    CASE
        WHEN i.message_id IS NOT NULL THEN m.deleted_at IS NULL
            AND (i.reason <> 'reaction' OR EXISTS (
                SELECT 1 FROM reactions r
                WHERE r.workspace_id = i.workspace_id AND r.message_id = i.message_id
                    AND r.member_id <> i.member_id
            ))
        WHEN t.deleted_at IS NOT NULL THEN false
        WHEN i.comment_id IS NOT NULL THEN c.deleted_at IS NULL
            AND (i.reason <> 'reaction' OR EXISTS (
                SELECT 1 FROM comment_reactions r
                WHERE r.workspace_id = i.workspace_id AND r.comment_id = i.comment_id
                    AND r.member_id <> i.member_id
            ))
        WHEN i.for_day IS NOT NULL THEN t.due_on IS NOT DISTINCT FROM i.for_day
            AND t.owner_id = i.member_id AND t.finished_at IS NULL AND NOT p.is_archived
        ELSE true
    END AS is_living
FROM inbox_items i
    LEFT JOIN messages m ON m.workspace_id = i.workspace_id AND m.id = i.message_id
    LEFT JOIN tasks t ON t.workspace_id = i.workspace_id AND t.id = i.task_id
    LEFT JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
    LEFT JOIN comments c ON c.workspace_id = i.workspace_id AND c.id = i.comment_id;

-- What the morning looks for.
CREATE INDEX tasks_by_date ON tasks (workspace_id, due_on)
    WHERE due_on IS NOT NULL AND deleted_at IS NULL AND finished_at IS NULL;


-- What the server does by itself at a time. No statement of the server writes
-- here except to try again later: every job is there exactly as long as what it
-- is about asks for it.

CREATE TABLE jobs (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    -- Sends a message, brings an item back, ends a pause, tells about dates.
    kind text NOT NULL CHECK (kind IN ('send', 'wake', 'quiet', 'dates')),
    -- The message, the item, the member, or the workspace.
    about bigint NOT NULL,
    due_at timestamptz NOT NULL,
    -- Later than `due_at` only after it failed.
    next_at timestamptz NOT NULL,
    tries integer NOT NULL DEFAULT 0 CHECK (tries >= 0),
    CONSTRAINT only_a_failed_one_waits_longer
        CHECK (CASE tries WHEN 0 THEN next_at = due_at ELSE next_at >= due_at END),
    PRIMARY KEY (workspace_id, kind, about)
);

CREATE INDEX jobs_by_time ON jobs (next_at);

CREATE FUNCTION set_job(place bigint, what text, which bigint, moment timestamptz) RETURNS void
LANGUAGE sql AS $$
    DELETE FROM jobs WHERE moment IS NULL AND workspace_id = place AND kind = what AND about = which;
    INSERT INTO jobs (workspace_id, kind, about, due_at, next_at)
    SELECT place, what, which, moment, moment WHERE moment IS NOT NULL
    ON CONFLICT (workspace_id, kind, about)
        DO UPDATE SET due_at = excluded.due_at, next_at = excluded.next_at, tries = 0;
$$;

CREATE FUNCTION keep_jobs() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    CASE TG_TABLE_NAME
        WHEN 'scheduled_messages' THEN
            IF TG_OP = 'DELETE' THEN
                PERFORM set_job(OLD.workspace_id, 'send', OLD.id, NULL);
            ELSE
                PERFORM set_job(NEW.workspace_id, 'send', NEW.id, CASE
                    WHEN NEW.deleted_at IS NULL AND NEW.problem IS NULL THEN NEW.send_at
                END);
            END IF;
        WHEN 'inbox_items' THEN
            IF TG_OP = 'DELETE' THEN
                PERFORM set_job(OLD.workspace_id, 'wake', OLD.id, NULL);
            ELSE
                PERFORM set_job(NEW.workspace_id, 'wake', NEW.id, NEW.later_until);
            END IF;
        WHEN 'member_settings' THEN
            IF TG_OP = 'DELETE' THEN
                PERFORM set_job(OLD.workspace_id, 'quiet', OLD.member_id, NULL);
            ELSE
                PERFORM set_job(NEW.workspace_id, 'quiet', NEW.member_id, NEW.quiet_until);
            END IF;
        WHEN 'workspaces' THEN
            PERFORM set_job(NEW.id, 'dates', NEW.id,
                morning(NEW.dates_told_on + 1, NEW.utc_offset_minutes));
    END CASE;
    RETURN NULL;
END
$$;

-- 08:00 of a day, `DAY_BEGINS` in the domain.
CREATE FUNCTION morning(day date, utc_offset_minutes integer) RETURNS timestamptz
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN (day + interval '8 hours' - utc_offset_minutes * interval '1 minute')
        AT TIME ZONE 'UTC';

-- The day of the last 08:00.
CREATE FUNCTION last_morning(moment timestamptz, utc_offset_minutes integer) RETURNS date
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN (moment AT TIME ZONE 'UTC' + utc_offset_minutes * interval '1 minute'
        - interval '8 hours')::date;

-- The last day whose dates were told to the owners of the tasks.
ALTER TABLE workspaces ADD COLUMN dates_told_on date;

-- The first morning after this tells what is due that day and what was due the day
-- before, and nothing older, so nobody finds a heap of old dates.
UPDATE workspaces SET dates_told_on = last_morning(now(), utc_offset_minutes) - 1;

ALTER TABLE workspaces ALTER COLUMN dates_told_on SET NOT NULL;

CREATE FUNCTION begin_with_the_last_morning() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.dates_told_on := coalesce(NEW.dates_told_on, last_morning(now(), NEW.utc_offset_minutes));
    RETURN NEW;
END
$$;

CREATE TRIGGER begin_with_the_last_morning BEFORE INSERT ON workspaces
    FOR EACH ROW EXECUTE FUNCTION begin_with_the_last_morning();

INSERT INTO jobs (workspace_id, kind, about, due_at, next_at)
SELECT id, 'dates', id, moment, moment
FROM workspaces, morning(dates_told_on + 1, utc_offset_minutes) AS moment;

CREATE TRIGGER keep_jobs AFTER INSERT OR UPDATE OF dates_told_on, utc_offset_minutes ON workspaces
    FOR EACH ROW EXECUTE FUNCTION keep_jobs();
CREATE TRIGGER keep_jobs AFTER INSERT OR DELETE OR UPDATE OF send_at, problem, deleted_at
    ON scheduled_messages FOR EACH ROW EXECUTE FUNCTION keep_jobs();
-- Most items never wait, and a call of everyone makes hundreds at once.
CREATE TRIGGER keep_new_jobs AFTER INSERT ON inbox_items
    FOR EACH ROW WHEN (NEW.later_until IS NOT NULL) EXECUTE FUNCTION keep_jobs();
CREATE TRIGGER keep_jobs AFTER UPDATE OF later_until ON inbox_items
    FOR EACH ROW WHEN (OLD.later_until IS DISTINCT FROM NEW.later_until)
    EXECUTE FUNCTION keep_jobs();
CREATE TRIGGER keep_old_jobs AFTER DELETE ON inbox_items
    FOR EACH ROW WHEN (OLD.later_until IS NOT NULL) EXECUTE FUNCTION keep_jobs();
CREATE TRIGGER keep_jobs AFTER INSERT OR DELETE OR UPDATE OF quiet_until ON member_settings
    FOR EACH ROW EXECUTE FUNCTION keep_jobs();


-- What a workspace holds, so that a snapshot stays small enough for the
-- application. Counted as it goes over the wire, and only what a snapshot has:
-- neither what is deleted nor comments.

-- At least the bytes of a text in JSON: what is written as an escape counts as
-- the longest one.
CREATE FUNCTION wire_bytes(words text) RETURNS integer
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN 2 + octet_length(regexp_replace(words, '[\x01-\x1f\x7f"\\]', '123456', 'g'));

CREATE TABLE held_bytes (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    -- Who holds it alone, or 0 for what the shared projects hold.
    keeper_id bigint NOT NULL,
    used_bytes bigint NOT NULL CHECK (used_bytes >= 0),
    PRIMARY KEY (workspace_id, keeper_id)
);

-- `bytes` more, or fewer.
CREATE FUNCTION hold(place bigint, keeper bigint, bytes numeric) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    IF bytes > 0 THEN
        INSERT INTO held_bytes AS there VALUES (place, keeper, bytes)
        ON CONFLICT (workspace_id, keeper_id)
            DO UPDATE SET used_bytes = there.used_bytes + excluded.used_bytes;
    ELSIF bytes < 0 THEN
        -- Without a row the whole workspace is going.
        UPDATE held_bytes SET used_bytes = used_bytes + bytes
        WHERE workspace_id = place AND keeper_id = keeper;
    END IF;
END
$$;

ALTER TABLE tasks
    -- What its other rows need: steps, values, files, and everything with a fixed
    -- size, but not its old keys. Those are at most one for each project.
    ADD COLUMN parts_bytes integer NOT NULL DEFAULT 0 CHECK (parts_bytes >= 0),
    ADD COLUMN held_bytes integer NOT NULL
        GENERATED ALWAYS AS (1000 + wire_bytes(title) + wire_bytes(description)) STORED;

CREATE FUNCTION part_bytes(what text, it jsonb) RETURNS integer
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN CASE what
        WHEN 'task_steps' THEN CASE
            WHEN it ->> 'deleted_at' IS NULL THEN 200 + wire_bytes(it ->> 'text') ELSE 0
        END
        WHEN 'task_values' THEN 100 + coalesce(wire_bytes(it ->> 'words'), 0)
        -- With a name of 255 characters.
        WHEN 'task_files' THEN CASE WHEN it ->> 'removed_at' IS NULL THEN 1400 ELSE 0 END
        ELSE 80
    END;

-- For each statement and not for each row: a counter that one transaction changes a
-- hundred thousand times gets slower with every time.
CREATE FUNCTION count_parts() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    changes jsonb;
BEGIN
    CASE TG_OP
        WHEN 'INSERT' THEN
            SELECT jsonb_agg(jsonb_build_array(to_jsonb(n), 1)) INTO changes FROM new_rows n;
        WHEN 'DELETE' THEN
            SELECT jsonb_agg(jsonb_build_array(to_jsonb(o), -1)) INTO changes FROM old_rows o;
        ELSE
            SELECT jsonb_agg(change) INTO changes FROM (
                SELECT jsonb_build_array(to_jsonb(n), 1) FROM new_rows n
                UNION ALL
                SELECT jsonb_build_array(to_jsonb(o), -1) FROM old_rows o
            ) AS every_one (change);
    END CASE;
    UPDATE tasks SET parts_bytes = parts_bytes + sums.bytes
    FROM (
        SELECT (it ->> 'workspace_id')::bigint AS workspace_id, task_id::bigint AS task_id,
            sum(sign * part_bytes(TG_TABLE_NAME, it))::integer AS bytes
        FROM (
            SELECT change -> 0, (change ->> 1)::integer
            FROM jsonb_array_elements(changes) AS change
        ) AS every_change (it, sign),
            unnest(ARRAY[it ->> 'task_id', it ->> 'low_id', it ->> 'high_id']) AS task_id
        WHERE task_id IS NOT NULL
        GROUP BY 1, 2
    ) AS sums
    WHERE tasks.workspace_id = sums.workspace_id AND tasks.id = sums.task_id AND sums.bytes <> 0;
    RETURN NULL;
END
$$;

CREATE FUNCTION count_tasks() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    -- A task without a project here is going with its whole workspace.
    CASE TG_OP
        WHEN 'INSERT' THEN
            PERFORM hold(workspace_id, keeper, sum(bytes)) FROM (
                SELECT p.workspace_id, coalesce(p.keeper_id, 0), n.held_bytes + n.parts_bytes
                FROM new_rows n
                    JOIN projects p ON p.workspace_id = n.workspace_id AND p.id = n.project_id
                WHERE n.deleted_at IS NULL
            ) AS every_one (workspace_id, keeper, bytes) GROUP BY workspace_id, keeper;
        WHEN 'DELETE' THEN
            PERFORM hold(workspace_id, keeper, -sum(bytes)) FROM (
                SELECT p.workspace_id, coalesce(p.keeper_id, 0), o.held_bytes + o.parts_bytes
                FROM old_rows o
                    JOIN projects p ON p.workspace_id = o.workspace_id AND p.id = o.project_id
                WHERE o.deleted_at IS NULL
            ) AS every_one (workspace_id, keeper, bytes) GROUP BY workspace_id, keeper;
        ELSE
            PERFORM hold(workspace_id, keeper, sum(bytes)) FROM (
                SELECT p.workspace_id, coalesce(p.keeper_id, 0), it.bytes
                FROM (
                    SELECT workspace_id, project_id, held_bytes + parts_bytes FROM new_rows
                    WHERE deleted_at IS NULL
                    UNION ALL
                    SELECT workspace_id, project_id, -held_bytes - parts_bytes FROM old_rows
                    WHERE deleted_at IS NULL
                ) AS it (workspace_id, project_id, bytes)
                    JOIN projects p ON p.workspace_id = it.workspace_id AND p.id = it.project_id
            ) AS every_one (workspace_id, keeper, bytes) GROUP BY workspace_id, keeper;
    END CASE;
    RETURN NULL;
END
$$;

CREATE FUNCTION count_templates() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    place bigint := coalesce(NEW.workspace_id, OLD.workspace_id);
    keeper bigint;
    bytes bigint := 0;
BEGIN
    SELECT coalesce(keeper_id, 0) INTO keeper FROM projects
    WHERE workspace_id = place AND id = coalesce(NEW.project_id, OLD.project_id);
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    IF TG_OP <> 'INSERT' AND OLD.deleted_at IS NULL THEN
        bytes := bytes - 200 - 2 * octet_length(OLD.plans::text);
    END IF;
    IF TG_OP <> 'DELETE' AND NEW.deleted_at IS NULL THEN
        bytes := bytes + 200 + 2 * octet_length(NEW.plans::text);
    END IF;
    PERFORM hold(place, keeper, bytes);
    RETURN NULL;
END
$$;

CREATE FUNCTION count_own() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM hold(OLD.workspace_id, own_keeper(TG_TABLE_NAME, to_jsonb(OLD)),
            -own_bytes(TG_TABLE_NAME, to_jsonb(OLD)));
    END IF;
    IF TG_OP <> 'DELETE' THEN
        PERFORM hold(NEW.workspace_id, own_keeper(TG_TABLE_NAME, to_jsonb(NEW)),
            own_bytes(TG_TABLE_NAME, to_jsonb(NEW)));
    END IF;
    RETURN NULL;
END
$$;

CREATE FUNCTION own_keeper(what text, it jsonb) RETURNS bigint
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN (it ->> CASE what WHEN 'scheduled_messages' THEN 'author_id' ELSE 'member_id' END)::bigint;

CREATE FUNCTION own_bytes(what text, it jsonb) RETURNS bigint
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN CASE
        WHEN it ->> 'deleted_at' IS NOT NULL THEN 0
        WHEN what = 'drafts'
            THEN 300 + wire_bytes(it ->> 'body') + octet_length((it -> 'others')::text)
        -- With ten files.
        WHEN what = 'scheduled_messages' THEN 14300 + wire_bytes(it ->> 'body')
        ELSE 300 + wire_bytes(it ->> 'name') + wire_bytes(it ->> 'setup')
    END;

UPDATE tasks SET parts_bytes = parts.bytes
FROM (
    SELECT workspace_id, task_id, sum(bytes)::integer AS bytes
    FROM (
        SELECT workspace_id, task_id, part_bytes('task_steps', to_jsonb(it)) AS bytes
        FROM task_steps AS it
        UNION ALL
        SELECT workspace_id, task_id, part_bytes('task_values', to_jsonb(it)) FROM task_values AS it
        UNION ALL
        SELECT workspace_id, task_id, part_bytes('task_files', to_jsonb(it)) FROM task_files AS it
        UNION ALL
        SELECT workspace_id, task_id, 80 FROM task_helpers
        UNION ALL
        SELECT workspace_id, task_id, 80 FROM task_tags
        UNION ALL
        SELECT workspace_id, unnest(ARRAY[low_id, high_id]), 80 FROM task_relations
    ) AS every_part
    GROUP BY workspace_id, task_id
) AS parts
WHERE tasks.workspace_id = parts.workspace_id AND tasks.id = parts.task_id;

INSERT INTO held_bytes
SELECT workspace_id, keeper_id, sum(bytes)
FROM (
    SELECT t.workspace_id, coalesce(p.keeper_id, 0) AS keeper_id,
        t.held_bytes + t.parts_bytes AS bytes
    FROM tasks t JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
    WHERE t.deleted_at IS NULL
    UNION ALL
    SELECT t.workspace_id, coalesce(p.keeper_id, 0), 200 + 2 * octet_length(t.plans::text)
    FROM templates t JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
    WHERE t.deleted_at IS NULL
) AS every_one
GROUP BY workspace_id, keeper_id;

CREATE TRIGGER count_new AFTER INSERT ON tasks
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION count_tasks();
CREATE TRIGGER count_changed AFTER UPDATE ON tasks
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION count_tasks();
CREATE TRIGGER count_gone AFTER DELETE ON tasks
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION count_tasks();
CREATE TRIGGER count_templates AFTER INSERT OR DELETE OR UPDATE OF plans, deleted_at ON templates
    FOR EACH ROW EXECUTE FUNCTION count_templates();

CREATE TRIGGER count_new AFTER INSERT ON task_steps
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_changed AFTER UPDATE ON task_steps
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_gone AFTER DELETE ON task_steps
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_new AFTER INSERT ON task_values
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_changed AFTER UPDATE ON task_values
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_gone AFTER DELETE ON task_values
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_new AFTER INSERT ON task_files
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_changed AFTER UPDATE ON task_files
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_gone AFTER DELETE ON task_files
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_new AFTER INSERT ON task_helpers
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_gone AFTER DELETE ON task_helpers
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_new AFTER INSERT ON task_tags
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_gone AFTER DELETE ON task_tags
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_new AFTER INSERT ON task_relations
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();
CREATE TRIGGER count_gone AFTER DELETE ON task_relations
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION count_parts();

CREATE TRIGGER count_own AFTER INSERT OR DELETE OR UPDATE OF body, others ON drafts
    FOR EACH ROW EXECUTE FUNCTION count_own();
CREATE TRIGGER count_own AFTER INSERT OR DELETE OR UPDATE OF body, deleted_at ON scheduled_messages
    FOR EACH ROW EXECUTE FUNCTION count_own();
CREATE TRIGGER count_own AFTER INSERT OR DELETE OR UPDATE OF name, setup, deleted_at ON saved_views
    FOR EACH ROW EXECUTE FUNCTION count_own();


-- Answers and events

ALTER TABLE commands
    -- A list of `ReplacedSection` of the protocol, if there were any.
    ADD COLUMN replaced_sections jsonb,
    ADD CONSTRAINT only_an_accepted_one_replaces_sections CHECK (
        replaced_sections IS NULL
        OR refused_reason IS NULL AND jsonb_typeof(replaced_sections) = 'array'
    );

ALTER TABLE events
    DROP CONSTRAINT events_kind_check,
    ADD CONSTRAINT events_kind_check CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'thread_mark', 'pin',
        'saved', 'emoji', 'project', 'task', 'tag', 'comment', 'template', 'access', 'team',
        'chat_choice', 'settings', 'section', 'saved_view', 'chat_draft', 'thread_draft',
        'task_draft', 'scheduled', 'inbox_item'
    )),
    DROP CONSTRAINT only_personal_ones_name_a_member,
    -- One about a task can name the only person whom it changed for, who has
    -- `only` in it.
    ADD CONSTRAINT only_personal_ones_name_a_member CHECK (
        kind = 'task' OR (kind IN (
            'read_mark', 'thread_mark', 'saved', 'access', 'chat_choice', 'settings', 'section',
            'saved_view', 'chat_draft', 'thread_draft', 'task_draft', 'scheduled', 'inbox_item'
        )) = (member_id IS NOT NULL)
    ),
    DROP CONSTRAINT events_before_kind_check,
    ADD CONSTRAINT events_before_kind_check
        CHECK (before_kind IN ('workspace', 'conversation', 'project', 'own')),
    DROP CONSTRAINT events_after_kind_check,
    ADD CONSTRAINT events_after_kind_check
        CHECK (after_kind IN ('workspace', 'conversation', 'project', 'own')),
    -- `own` is the scope of the member alone.
    ADD CONSTRAINT own_is_of_the_member CHECK (
        (before_kind IS DISTINCT FROM 'own' OR before_id IS NOT DISTINCT FROM member_id)
        AND (after_kind IS DISTINCT FROM 'own' OR after_id IS NOT DISTINCT FROM member_id)
    );

-- Tasks and read marks have more to say from now on, but no event tells of it. A
-- new epoch makes every copy load again, also one that a newer application loaded
-- from this server before. What waits in a queue stays there.
UPDATE server_state SET epoch = decode(replace(gen_random_uuid()::text, '-', ''), 'hex');
