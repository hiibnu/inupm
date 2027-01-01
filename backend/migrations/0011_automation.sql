-- Rules that act by themselves, and the audit. Sections 100 to 106 of
-- docs/ARCHITECTURE.md.

CREATE TABLE rules (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    -- As long as in `limits` of the protocol. It stays when the rest goes,
    -- because what the rule did carries it.
    name text NOT NULL CHECK (name <> '' AND char_length(name) <= 48),
    -- Its home is one of both.
    conversation_id bigint,
    project_id bigint,
    -- The trigger, the conditions, and the deeds of a `RulePlan`. Nothing for
    -- one that went for good.
    plan jsonb,
    event text GENERATED ALWAYS AS (plan -> 'trigger' ->> 'when') STORED,
    made_by bigint NOT NULL,
    made_at timestamptz NOT NULL,
    runs_as bigint NOT NULL,
    is_on boolean NOT NULL DEFAULT true,
    deleted_at timestamptz,
    last_run_id bigint,
    -- When it has to look at the clock, for `time` and `late`.
    next_at timestamptz,
    is_awake boolean NOT NULL
        GENERATED ALWAYS AS (is_on AND deleted_at IS NULL AND plan IS NOT NULL) STORED,
    held_bytes integer NOT NULL
        GENERATED ALWAYS AS (400 + wire_bytes(name) + coalesce(octet_length(plan::text), 0)) STORED,
    CONSTRAINT a_rule_has_one_home CHECK (num_nonnulls(conversation_id, project_id) = 1),
    CONSTRAINT a_rule_has_a_plan CHECK (plan IS NOT NULL OR deleted_at IS NOT NULL),
    CONSTRAINT a_plan_has_a_trigger CHECK (
        plan IS NULL OR coalesce(CASE plan -> 'trigger' ->> 'when'
            WHEN 'stage' THEN project_id IS NOT NULL
            WHEN 'late' THEN project_id IS NOT NULL
            WHEN 'tagged' THEN project_id IS NOT NULL
            WHEN 'words' THEN conversation_id IS NOT NULL
            WHEN 'joined' THEN conversation_id IS NOT NULL
            WHEN 'time' THEN true
        END, false)
    ),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id) REFERENCES workspaces (id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversations (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, made_by) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, runs_as) REFERENCES members (workspace_id, id)
);

-- Looked at with every message and every change of a task.
CREATE INDEX rules_of_channel ON rules (workspace_id, conversation_id, event) WHERE is_awake;
CREATE INDEX rules_of_project ON rules (workspace_id, project_id, event) WHERE is_awake;
CREATE INDEX deleted_rules ON rules (deleted_at) WHERE deleted_at IS NOT NULL AND plan IS NOT NULL;

CREATE TABLE rule_runs (
    workspace_id bigint NOT NULL,
    id bigint GENERATED ALWAYS AS IDENTITY (MAXVALUE 36028797018963967),
    rule_id bigint NOT NULL,
    ran_at timestamptz NOT NULL,
    -- `RunSubject` and `RunOutcome` of the protocol.
    subject jsonb NOT NULL,
    outcome jsonb NOT NULL,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, rule_id) REFERENCES rules (workspace_id, id) ON DELETE CASCADE
);

CREATE INDEX runs_of_rule ON rule_runs (workspace_id, rule_id, id);

-- What rules have to answer. Each goes with its answer.
CREATE TABLE rule_calls (
    workspace_id bigint NOT NULL,
    id bigint GENERATED ALWAYS AS IDENTITY (MAXVALUE 36028797018963967),
    rule_id bigint NOT NULL,
    subject jsonb NOT NULL,
    -- The rules that led to it, the first one first.
    chain bigint[] NOT NULL CHECK (cardinality(chain) <= 3),
    heard_at timestamptz NOT NULL,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, rule_id) REFERENCES rules (workspace_id, id) ON DELETE CASCADE
);

CREATE INDEX calls_of_rule ON rule_calls (workspace_id, rule_id);

-- Late tasks that a rule knows of, until they have more time.
CREATE TABLE known_late (
    workspace_id bigint NOT NULL,
    rule_id bigint NOT NULL,
    task_id bigint NOT NULL,
    PRIMARY KEY (workspace_id, rule_id, task_id),
    FOREIGN KEY (workspace_id, rule_id) REFERENCES rules (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE
);

CREATE INDEX known_late_tasks ON known_late (workspace_id, task_id);
-- For the next one that becomes late.
CREATE INDEX tasks_of_project_by_date ON tasks (workspace_id, project_id, due_on)
    WHERE due_on IS NOT NULL AND deleted_at IS NULL AND finished_at IS NULL;

CREATE FUNCTION count_rules() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    bytes bigint := 0;
BEGIN
    IF TG_OP <> 'INSERT' AND OLD.deleted_at IS NULL THEN
        bytes := bytes - OLD.held_bytes;
    END IF;
    IF TG_OP <> 'DELETE' AND NEW.deleted_at IS NULL THEN
        bytes := bytes + NEW.held_bytes;
    END IF;
    PERFORM hold(coalesce(NEW.workspace_id, OLD.workspace_id), 0, bytes);
    RETURN NULL;
END
$$;

CREATE TRIGGER count AFTER INSERT OR UPDATE OR DELETE ON rules
    FOR EACH ROW EXECUTE FUNCTION count_rules();


-- What they do by themselves

ALTER TABLE jobs
    DROP CONSTRAINT jobs_kind_check,
    ADD CONSTRAINT jobs_kind_check
        CHECK (kind IN ('send', 'wake', 'quiet', 'dates', 'ring', 'rule', 'clock'));

CREATE FUNCTION keep_rule_calls() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM set_job(OLD.workspace_id, 'rule', OLD.id, NULL);
    ELSE
        PERFORM set_job(NEW.workspace_id, 'rule', NEW.id, NEW.heard_at);
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER keep_jobs AFTER INSERT OR DELETE ON rule_calls
    FOR EACH ROW EXECUTE FUNCTION keep_rule_calls();

CREATE FUNCTION keep_rule_clock() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM set_job(OLD.workspace_id, 'clock', OLD.id, NULL);
    ELSE
        PERFORM set_job(NEW.workspace_id, 'clock', NEW.id,
            CASE WHEN NEW.is_awake THEN NEW.next_at END);
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER keep_new_jobs AFTER INSERT OR DELETE ON rules
    FOR EACH ROW EXECUTE FUNCTION keep_rule_clock();
CREATE TRIGGER keep_jobs AFTER UPDATE ON rules
    FOR EACH ROW WHEN (
        (OLD.next_at, OLD.is_awake) IS DISTINCT FROM (NEW.next_at, NEW.is_awake)
    ) EXECUTE FUNCTION keep_rule_clock();


-- Who did it. The person beside it is the one the rule ran as.

ALTER TABLE messages
    ADD COLUMN rule_id bigint,
    ADD COLUMN quote_rule_id bigint,
    ADD CONSTRAINT a_quoted_rule_is_in_a_quote
        CHECK (quote_rule_id IS NULL OR quote_author_id IS NOT NULL),
    ADD FOREIGN KEY (workspace_id, rule_id) REFERENCES rules (workspace_id, id)
        ON DELETE SET NULL (rule_id),
    ADD FOREIGN KEY (workspace_id, quote_rule_id) REFERENCES rules (workspace_id, id)
        ON DELETE SET NULL (quote_rule_id);
CREATE INDEX messages_by_rule ON messages (workspace_id, rule_id) WHERE rule_id IS NOT NULL;
CREATE INDEX messages_quoting_rule ON messages (workspace_id, quote_rule_id)
    WHERE quote_rule_id IS NOT NULL;

ALTER TABLE task_changes
    ADD COLUMN rule_id bigint,
    ADD FOREIGN KEY (workspace_id, rule_id) REFERENCES rules (workspace_id, id)
        ON DELETE SET NULL (rule_id);
CREATE INDEX task_changes_by_rule ON task_changes (workspace_id, rule_id)
    WHERE rule_id IS NOT NULL;

ALTER TABLE approvals
    ADD COLUMN rule_id bigint,
    ADD FOREIGN KEY (workspace_id, rule_id) REFERENCES rules (workspace_id, id)
        ON DELETE SET NULL (rule_id);
CREATE INDEX approvals_by_rule ON approvals (workspace_id, rule_id) WHERE rule_id IS NOT NULL;


-- The inbox. What a rule tells someone stands in the item itself, because they
-- may not see the rule, and its run goes sooner.

ALTER TABLE inbox_items
    DROP CONSTRAINT an_item_is_about_one_thing,
    DROP CONSTRAINT one_item_for_one_thing,
    DROP CONSTRAINT nobody_tells_themselves,
    ADD COLUMN rule_id bigint,
    ADD COLUMN run_id bigint,
    ADD COLUMN told text CHECK (told <> ''),
    -- `RunSubject` of the protocol.
    ADD COLUMN told_about jsonb;
ALTER TABLE inbox_items
    ADD CONSTRAINT an_item_is_about_one_thing CHECK (
        CASE
            WHEN reason = 'rule' THEN rule_id IS NOT NULL AND run_id IS NOT NULL
                AND num_nonnulls(message_id, task_id, comment_id, approval_id, doc_comment_id,
                    check_in_id) = 0
            WHEN run_id IS NOT NULL THEN false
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
    -- What a rule did as someone, they did not do.
    ADD CONSTRAINT nobody_tells_themselves CHECK (
        CASE WHEN reason IN ('due', 'overdue') THEN from_id = member_id
            ELSE from_id <> member_id OR rule_id IS NOT NULL END
    ),
    ADD CONSTRAINT what_a_rule_tells_is_whole
        CHECK (num_nonnulls(run_id, told, told_about) IN (0, 3)),
    ADD CONSTRAINT one_item_for_one_thing UNIQUE NULLS NOT DISTINCT
        (workspace_id, member_id, class, message_id, task_id, comment_id, approval_id,
            doc_comment_id, check_in_id, run_id),
    ADD FOREIGN KEY (workspace_id, rule_id) REFERENCES rules (workspace_id, id)
        ON DELETE CASCADE;

CREATE INDEX items_by_rule ON inbox_items (workspace_id, rule_id, member_id) WHERE rule_id IS NOT NULL;

-- As before, with four columns more. No more tables in its FROM, see 0010.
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
    i.approval_id, i.doc_id, i.doc_comment_id, i.goal_id, i.check_in_id,
    i.rule_id, i.run_id, i.told, i.told_about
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
        'doc', 'doc_comment', 'goal', 'check_in', 'rule'
    ));


-- What people did to run the workspace. Only ever added to, and read by those
-- who run it. It begins with this version.

CREATE TABLE audit_entries (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint GENERATED ALWAYS AS IDENTITY (MAXVALUE 36028797018963967),
    by_id bigint NOT NULL,
    at timestamptz NOT NULL,
    -- `Audited` of the protocol, with the name of a rule for everyone.
    what jsonb NOT NULL,
    -- The `Scope` that a rule was in then, which says who reads its name.
    home jsonb,
    CONSTRAINT an_entry_says_what CHECK (jsonb_typeof(what -> 'what') IS NOT DISTINCT FROM 'string'),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, by_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX old_audit_entries ON audit_entries (at);
