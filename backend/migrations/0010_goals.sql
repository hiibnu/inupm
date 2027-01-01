-- Goals and what people say about them. Sections 95 to 99 of docs/ARCHITECTURE.md.

CREATE TABLE goals (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    -- As long as in `limits` of the protocol, like every text below.
    title text NOT NULL CHECK (title <> '' AND char_length(title) <= 120),
    owner_id bigint NOT NULL,
    year smallint NOT NULL CHECK (year BETWEEN 2000 AND 2999),
    quarter smallint NOT NULL CHECK (quarter BETWEEN 1 AND 4),
    deleted_at timestamptz,
    -- What its results, links, and living check-ins need over the wire. Triggers
    -- count it.
    parts_bytes bigint NOT NULL DEFAULT 0 CHECK (parts_bytes >= 0),
    held_bytes integer NOT NULL GENERATED ALWAYS AS (400 + wire_bytes(title)) STORED,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id) REFERENCES workspaces (id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, owner_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX deleted_goals ON goals (deleted_at) WHERE deleted_at IS NOT NULL;

-- One that was taken out stays, because check-ins name it, and it can come back.
CREATE TABLE goal_results (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    goal_id bigint NOT NULL,
    title text NOT NULL CHECK (title <> '' AND char_length(title) <= 120),
    -- In thousandths. Nothing for the share of the linked tasks.
    from_value bigint,
    to_value bigint,
    unit text NOT NULL DEFAULT '' CHECK (char_length(unit) <= 40),
    is_gone boolean NOT NULL DEFAULT false,
    CONSTRAINT a_number_goes_somewhere CHECK (
        from_value IS NULL AND to_value IS NULL AND unit = ''
        OR from_value IS NOT NULL AND to_value IS NOT NULL AND from_value <> to_value
    ),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, goal_id, id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id) ON DELETE CASCADE
);

CREATE TABLE goal_projects (
    workspace_id bigint NOT NULL,
    goal_id bigint NOT NULL,
    project_id bigint NOT NULL,
    PRIMARY KEY (workspace_id, goal_id, project_id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
        ON DELETE CASCADE
);

CREATE INDEX goals_of_project ON goal_projects (workspace_id, project_id);

CREATE TABLE goal_tasks (
    workspace_id bigint NOT NULL,
    goal_id bigint NOT NULL,
    task_id bigint NOT NULL,
    PRIMARY KEY (workspace_id, goal_id, task_id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id) ON DELETE CASCADE,
    -- Without an action: whoever holds the goal must hear of it.
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id)
);

CREATE INDEX goals_of_task ON goal_tasks (workspace_id, task_id);

CREATE TABLE check_ins (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    goal_id bigint NOT NULL,
    by_id bigint NOT NULL,
    said_at timestamptz NOT NULL,
    status text NOT NULL CHECK (status IN ('on_track', 'at_risk', 'behind')),
    note text NOT NULL CHECK (char_length(note) <= 2000),
    deleted_at timestamptz,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, goal_id, id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, by_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX deleted_check_ins ON check_ins (deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE check_in_values (
    workspace_id bigint NOT NULL,
    goal_id bigint NOT NULL,
    check_in_id bigint NOT NULL,
    result_id bigint NOT NULL,
    -- In thousandths.
    value bigint NOT NULL,
    PRIMARY KEY (workspace_id, check_in_id, result_id),
    FOREIGN KEY (workspace_id, goal_id, check_in_id)
        REFERENCES check_ins (workspace_id, goal_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, goal_id, result_id)
        REFERENCES goal_results (workspace_id, goal_id, id) ON DELETE CASCADE
);

-- Otherwise a goal that goes for good looks at every value for each result.
CREATE INDEX values_of_result ON check_in_values (workspace_id, goal_id, result_id);


-- What they take of a snapshot, as section 62 says. They count for everyone.

CREATE FUNCTION result_bytes(it goal_results) RETURNS bigint
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    RETURN CASE WHEN it.id IS NULL OR it.is_gone THEN 0
        ELSE 200 + wire_bytes(it.title) + wire_bytes(it.unit)
    END;

-- With the largest number of values there can be.
CREATE FUNCTION check_in_bytes(it check_ins) RETURNS bigint
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    RETURN CASE WHEN it.id IS NULL OR it.deleted_at IS NOT NULL THEN 0
        ELSE 700 + wire_bytes(it.note)
    END;

CREATE FUNCTION grow_goal(place bigint, goal bigint, bytes bigint) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    IF bytes <> 0 THEN
        -- Without a row the whole goal is going.
        UPDATE goals SET parts_bytes = parts_bytes + bytes
        WHERE workspace_id = place AND id = goal;
    END IF;
END
$$;

CREATE FUNCTION count_goal_results() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM grow_goal(coalesce(NEW.workspace_id, OLD.workspace_id),
        coalesce(NEW.goal_id, OLD.goal_id), result_bytes(NEW) - result_bytes(OLD));
    RETURN NULL;
END
$$;

CREATE TRIGGER count AFTER INSERT OR UPDATE OR DELETE ON goal_results
    FOR EACH ROW EXECUTE FUNCTION count_goal_results();

CREATE FUNCTION count_check_ins() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM grow_goal(coalesce(NEW.workspace_id, OLD.workspace_id),
        coalesce(NEW.goal_id, OLD.goal_id), check_in_bytes(NEW) - check_in_bytes(OLD));
    RETURN NULL;
END
$$;

CREATE TRIGGER count AFTER INSERT OR UPDATE OR DELETE ON check_ins
    FOR EACH ROW EXECUTE FUNCTION count_check_ins();

CREATE FUNCTION count_goal_links() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM grow_goal(coalesce(NEW.workspace_id, OLD.workspace_id),
        coalesce(NEW.goal_id, OLD.goal_id), CASE TG_OP WHEN 'INSERT' THEN 20 ELSE -20 END);
    RETURN NULL;
END
$$;

CREATE TRIGGER count AFTER INSERT OR DELETE ON goal_projects
    FOR EACH ROW EXECUTE FUNCTION count_goal_links();
CREATE TRIGGER count AFTER INSERT OR DELETE ON goal_tasks
    FOR EACH ROW EXECUTE FUNCTION count_goal_links();

CREATE FUNCTION count_goals() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    bytes bigint := 0;
BEGIN
    IF TG_OP <> 'INSERT' AND OLD.deleted_at IS NULL THEN
        bytes := bytes - OLD.held_bytes - OLD.parts_bytes;
    END IF;
    IF TG_OP <> 'DELETE' AND NEW.deleted_at IS NULL THEN
        bytes := bytes + NEW.held_bytes + NEW.parts_bytes;
    END IF;
    PERFORM hold(coalesce(NEW.workspace_id, OLD.workspace_id), 0, bytes);
    RETURN NULL;
END
$$;

CREATE TRIGGER count AFTER INSERT OR UPDATE OR DELETE ON goals
    FOR EACH ROW EXECUTE FUNCTION count_goals();


-- The inbox

ALTER TABLE inbox_items
    DROP CONSTRAINT an_item_is_about_one_thing,
    DROP CONSTRAINT one_item_for_one_thing,
    ADD COLUMN goal_id bigint,
    ADD COLUMN check_in_id bigint;
ALTER TABLE inbox_items
    ADD CONSTRAINT an_item_is_about_one_thing CHECK (
        CASE
            WHEN reason IN ('approval', 'answered') THEN approval_id IS NOT NULL
                AND num_nonnulls(message_id, task_id, comment_id, doc_comment_id, check_in_id) = 0
            WHEN approval_id IS NOT NULL THEN false
            WHEN reason = 'check_in' THEN check_in_id IS NOT NULL
                AND num_nonnulls(message_id, task_id, comment_id, doc_comment_id) = 0
            WHEN check_in_id IS NOT NULL THEN false
            WHEN doc_comment_id IS NOT NULL THEN reason IN ('mention', 'reply', 'doc_comment')
                AND num_nonnulls(message_id, task_id, comment_id) = 0
            WHEN reason IN ('assigned', 'due', 'overdue')
                THEN task_id IS NOT NULL AND message_id IS NULL AND comment_id IS NULL
            WHEN reason = 'comment' THEN comment_id IS NOT NULL AND message_id IS NULL
            WHEN reason IN ('mention', 'reply', 'reaction')
                THEN num_nonnulls(message_id, comment_id) = 1
            ELSE false
        END
    ),
    ADD CONSTRAINT a_check_in_is_about_its_goal
        CHECK ((goal_id IS NULL) = (check_in_id IS NULL)),
    ADD CONSTRAINT one_item_for_one_thing UNIQUE NULLS NOT DISTINCT
        (workspace_id, member_id, class, message_id, task_id, comment_id, approval_id,
            doc_comment_id, check_in_id),
    ADD FOREIGN KEY (workspace_id, goal_id, check_in_id)
        REFERENCES check_ins (workspace_id, goal_id, id) ON DELETE CASCADE;

CREATE INDEX items_of_goal ON inbox_items (workspace_id, goal_id, check_in_id)
    WHERE goal_id IS NOT NULL;

-- No more tables in its FROM: with the one that says which items are wanted it
-- has 8, and above that (join_collapse_limit) PostgreSQL reads every item first.
CREATE OR REPLACE VIEW known_items AS
SELECT i.workspace_id, i.id, i.member_id, i.reason, i.message_id, i.task_id, i.comment_id,
    i.from_id, i.at, i.raised, i.shown_at, i.later_until, i.is_read, i.is_cleared, i.for_day,
    coalesce(m.conversation_id, d.conversation_id) AS conversation_id, m.thread_id, m.position,
    coalesce(t.project_id, d.project_id) AS project_id,
    CASE
        WHEN i.message_id IS NOT NULL THEN m.deleted_at IS NULL
            AND (i.reason <> 'reaction' OR EXISTS (
                SELECT 1 FROM reactions r
                WHERE r.workspace_id = i.workspace_id AND r.message_id = i.message_id
                    AND r.member_id <> i.member_id
            ))
        WHEN i.doc_id IS NOT NULL THEN d.deleted_at IS NULL AND s.deleted_at IS NULL
        WHEN i.goal_id IS NOT NULL THEN EXISTS (
            SELECT 1 FROM check_ins n
                JOIN goals g ON g.workspace_id = n.workspace_id AND g.id = n.goal_id
            WHERE n.workspace_id = i.workspace_id AND n.id = i.check_in_id
                AND n.deleted_at IS NULL AND g.deleted_at IS NULL
        )
        WHEN i.reason = 'answered' THEN EXISTS (
            SELECT 1 FROM approval_people a
            WHERE a.workspace_id = i.workspace_id AND a.approval_id = i.approval_id
                AND a.is_yes IS NOT NULL
        )
        -- It was their turn, so all before them said yes.
        WHEN i.approval_id IS NOT NULL THEN NOT EXISTS (
            SELECT 1 FROM approvals q
                JOIN approval_people me ON me.workspace_id = q.workspace_id
                    AND me.approval_id = q.id AND me.member_id = i.member_id
                JOIN approval_people a ON a.workspace_id = q.workspace_id
                    AND a.approval_id = q.id AND a.place < me.place
            WHERE q.workspace_id = i.workspace_id AND q.id = i.approval_id AND q.is_in_order
                AND a.is_yes IS NOT true
        )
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
    END AS is_living,
    i.approval_id, i.doc_id, i.doc_comment_id, i.goal_id, i.check_in_id
FROM inbox_items i
    LEFT JOIN messages m ON m.workspace_id = i.workspace_id AND m.id = i.message_id
    LEFT JOIN tasks t ON t.workspace_id = i.workspace_id AND t.id = i.task_id
    LEFT JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
    LEFT JOIN comments c ON c.workspace_id = i.workspace_id AND c.id = i.comment_id
    LEFT JOIN docs d ON d.workspace_id = i.workspace_id AND d.id = i.doc_id
    LEFT JOIN doc_comments s ON s.workspace_id = i.workspace_id AND s.id = i.doc_comment_id;

ALTER TABLE events
    DROP CONSTRAINT events_kind_check,
    ADD CONSTRAINT events_kind_check CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'thread_mark', 'pin',
        'saved', 'emoji', 'project', 'task', 'tag', 'comment', 'template', 'access', 'team',
        'chat_choice', 'settings', 'section', 'saved_view', 'chat_draft', 'thread_draft',
        'task_draft', 'scheduled', 'inbox_item', 'call', 'meeting', 'approval',
        'doc', 'doc_comment', 'goal', 'check_in'
    )),
    -- `goals` is one scope, with the number of the workspace.
    DROP CONSTRAINT events_before_kind_check,
    ADD CONSTRAINT events_before_kind_check
        CHECK (before_kind IN ('workspace', 'conversation', 'project', 'own', 'goals')),
    DROP CONSTRAINT events_after_kind_check,
    ADD CONSTRAINT events_after_kind_check
        CHECK (after_kind IN ('workspace', 'conversation', 'project', 'own', 'goals'));
