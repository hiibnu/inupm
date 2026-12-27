-- Whole tasks: projects that people make and set up, tags, steps, comments,
-- files, subtasks, relations, repeating, templates, history, and links between
-- messages and tasks.
-- docs/ARCHITECTURE.md, sections 31 to 45, explains the algorithms.
--
-- Everything that is new here fits what is there: every task so far has only
-- its title, description, status, owner, priority, and dates.


-- Projects

ALTER TABLE workspaces
    -- Starts the keys of private tasks, the same for everyone. No shared project
    -- can have it, so nobody ever learns from a refusal what someone else keeps.
    ADD COLUMN private_prefix text NOT NULL DEFAULT 'PR' CHECK (private_prefix ~ '^[A-Z]{2,5}$');

UPDATE workspaces SET private_prefix = coalesce(
    (
        SELECT min(prefix) FROM projects
        WHERE workspace_id = workspaces.id AND keeper_id IS NOT NULL
    ),
    (
        SELECT prefix FROM (
            SELECT 0 AS nth, 'PR' AS prefix
            UNION ALL SELECT nth, 'P' || chr(64 + nth) FROM generate_series(1, 26) AS nth
            UNION ALL SELECT 26 + nth, 'PR' || chr(64 + nth) FROM generate_series(1, 26) AS nth
        ) AS choice
        WHERE NOT EXISTS (
            SELECT 1 FROM projects p
            WHERE p.workspace_id = workspaces.id AND p.prefix = choice.prefix
        )
        ORDER BY nth LIMIT 1
    )
);

ALTER TABLE projects
    DROP CONSTRAINT projects_workspace_id_prefix_key,
    ADD CONSTRAINT a_project_name_is_short CHECK (length(name) <= 40),
    ADD CONSTRAINT a_private_project_stays_open CHECK (keeper_id IS NULL OR NOT is_archived);

CREATE UNIQUE INDEX one_project_with_a_prefix ON projects (workspace_id, prefix)
    WHERE keeper_id IS NULL;
CREATE UNIQUE INDEX one_project_with_a_name ON projects (workspace_id, folded(name))
    WHERE keeper_id IS NULL;
CREATE UNIQUE INDEX one_private_project_for_a_person ON projects (workspace_id, keeper_id)
    WHERE keeper_id IS NOT NULL;

-- Everyone gets a private one, also those who left, for when they come back.
-- The number is made as `IdMint::next_project` does it, and is above every one
-- that is there.
WITH missing AS (
    SELECT m.workspace_id, m.id AS keeper_id,
        greatest(
            ((extract(epoch FROM now()) * 1000)::bigint - 1767225600000) * 2048,
            (SELECT max(p.id) FROM projects p WHERE p.workspace_id = m.workspace_id)
        ) + row_number() OVER (PARTITION BY m.workspace_id ORDER BY m.id) AS id
    FROM members m
    WHERE NOT EXISTS (
        SELECT 1 FROM projects p WHERE p.workspace_id = m.workspace_id AND p.keeper_id = m.id
    )
), made AS (
    INSERT INTO projects (workspace_id, id, name, prefix, keeper_id)
    SELECT missing.workspace_id, missing.id, 'Pribadi', w.private_prefix, keeper_id
    FROM missing JOIN workspaces w ON w.id = missing.workspace_id
    RETURNING workspace_id, id
)
INSERT INTO stages (workspace_id, id, project_id, kind, place)
SELECT made.workspace_id, made.id * 10 + number, made.id, kind, number
FROM made, (VALUES (0, 'not_started'), (1, 'in_progress'), (2, 'in_review'), (3, 'blocked'),
    (4, 'done')) AS standard (number, kind);

CREATE FUNCTION keep_projects() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (NEW.keeper_id IS NOT NULL) <> (
        SELECT private_prefix = NEW.prefix FROM workspaces WHERE id = NEW.workspace_id
    ) THEN
        RAISE EXCEPTION 'only private projects have the prefix of private projects'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'prefixes_stay_apart';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER keep_projects BEFORE INSERT ON projects
    FOR EACH ROW EXECUTE FUNCTION keep_projects();

CREATE FUNCTION keep_what_a_project_is() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'a project keeps its prefix and its keeper'
        USING ERRCODE = 'check_violation', CONSTRAINT = 'keep_what_a_project_is';
END
$$;

CREATE TRIGGER keep_what_a_project_is BEFORE UPDATE OF prefix, keeper_id ON projects
    FOR EACH ROW
    WHEN (ROW (OLD.prefix, OLD.keeper_id) IS DISTINCT FROM ROW (NEW.prefix, NEW.keeper_id))
    EXECUTE FUNCTION keep_what_a_project_is();

CREATE FUNCTION keep_one_project_open() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM projects
        WHERE workspace_id = NEW.workspace_id AND keeper_id IS NULL AND NOT is_archived
    ) THEN
        RAISE EXCEPTION 'one shared project stays open'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'keep_one_project_open';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER keep_one_project_open AFTER UPDATE OF is_archived ON projects
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (NEW.is_archived) EXECUTE FUNCTION keep_one_project_open();


-- Statuses

ALTER TABLE stages
    ADD COLUMN is_there boolean NOT NULL GENERATED ALWAYS AS (deleted_at IS NULL) STORED,
    -- What its tasks got when it was deleted.
    ADD COLUMN replaced_by bigint,
    ADD CONSTRAINT only_a_deleted_stage_is_replaced
        CHECK (replaced_by IS NULL OR deleted_at IS NOT NULL AND replaced_by <> id),
    ADD FOREIGN KEY (workspace_id, project_id, replaced_by)
        REFERENCES stages (workspace_id, project_id, id),
    ADD CONSTRAINT a_stage_name_is_short CHECK (length(name) <= 24),
    ADD CONSTRAINT stages_by_life UNIQUE (workspace_id, project_id, id, is_there);

CREATE UNIQUE INDEX one_stage_with_a_name ON stages (workspace_id, project_id, folded(name))
    WHERE deleted_at IS NULL AND name IS NOT NULL;

CREATE FUNCTION keep_stages() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM projects WHERE workspace_id = OLD.workspace_id AND id = OLD.project_id)
        AND (
            SELECT count(DISTINCT kind) < 2 FROM stages
            WHERE workspace_id = OLD.workspace_id AND project_id = OLD.project_id
                AND deleted_at IS NULL AND kind IN ('not_started', 'done')
        )
    THEN
        RAISE EXCEPTION 'work can begin and end in every project'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'keep_stages';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER keep_stages AFTER DELETE OR UPDATE OF deleted_at, kind ON stages
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION keep_stages();


-- Fields

CREATE TABLE fields (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    project_id bigint NOT NULL,
    name text NOT NULL,
    kind text NOT NULL
        CHECK (kind IN ('text', 'number', 'choice', 'date', 'person', 'checkbox')),
    is_shown boolean NOT NULL,
    -- One order in a project, in which deleted ones keep their place.
    rank bigint NOT NULL,
    deleted_at timestamptz,
    CONSTRAINT a_field_has_a_name CHECK (name <> '' AND length(name) <= 24),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, id, kind),
    UNIQUE (workspace_id, project_id, rank) DEFERRABLE INITIALLY IMMEDIATE,
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
        ON DELETE CASCADE
);

CREATE UNIQUE INDEX one_field_with_a_name ON fields (workspace_id, project_id, folded(name))
    WHERE deleted_at IS NULL;

CREATE TABLE field_options (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    field_id bigint NOT NULL,
    field_kind text GENERATED ALWAYS AS ('choice') STORED,
    name text NOT NULL,
    color bigint NOT NULL CHECK (color >= 0),
    -- From 1 on, in the order they were added.
    place integer NOT NULL,
    deleted_at timestamptz,
    CONSTRAINT an_option_has_a_name CHECK (name <> '' AND length(name) <= 24),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, field_id, id),
    UNIQUE (workspace_id, field_id, place),
    CONSTRAINT only_a_choice_has_options FOREIGN KEY (workspace_id, field_id, field_kind)
        REFERENCES fields (workspace_id, id, kind) ON DELETE CASCADE
);

CREATE UNIQUE INDEX one_option_with_a_name
    ON field_options (workspace_id, field_id, folded(name))
    WHERE deleted_at IS NULL;


-- Tags

CREATE TABLE tags (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    -- The only person who knows of it, because only private tasks ever had it.
    keeper_id bigint,
    name text NOT NULL,
    color bigint NOT NULL CHECK (color >= 0),
    deleted_at timestamptz,
    -- Means this one on every task. Comes and goes without touching the tasks.
    merged_into bigint,
    is_live boolean NOT NULL
        GENERATED ALWAYS AS (deleted_at IS NULL AND merged_into IS NULL) STORED,
    CONSTRAINT a_tag_has_a_name CHECK (name <> '' AND length(name) <= 24),
    CONSTRAINT a_tag_ends_in_one_way CHECK (deleted_at IS NULL OR merged_into IS NULL),
    CONSTRAINT a_tag_does_not_mean_itself CHECK (merged_into <> id),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, keeper_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, merged_into) REFERENCES tags (workspace_id, id)
);

CREATE UNIQUE INDEX one_tag_with_a_name
    ON tags (workspace_id, coalesce(keeper_id, 0), folded(name))
    WHERE deleted_at IS NULL AND merged_into IS NULL;
CREATE INDEX tags_merged_into ON tags (workspace_id, merged_into) WHERE merged_into IS NOT NULL;

CREATE FUNCTION keep_tags() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    -- What others may know, they know for good.
    IF TG_OP = 'UPDATE' AND NEW.keeper_id IS DISTINCT FROM OLD.keeper_id
        AND NEW.keeper_id IS NOT NULL
    THEN
        RAISE EXCEPTION 'a shared tag stays shared'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'a_shared_tag_stays_shared';
    END IF;
    IF NEW.merged_into IS NOT NULL AND EXISTS (
        SELECT 1 FROM tags
        WHERE workspace_id = NEW.workspace_id AND id = NEW.merged_into
            AND keeper_id IS NOT NULL AND keeper_id IS DISTINCT FROM NEW.keeper_id
    ) THEN
        RAISE EXCEPTION 'a shared tag cannot mean a private one'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'a_shared_tag_means_a_shared_one';
    END IF;
    IF NEW.merged_into IS NOT NULL AND EXISTS (
        WITH RECURSIVE meant (id) AS (
            SELECT NEW.merged_into
            UNION
            SELECT t.merged_into FROM meant JOIN tags t
                ON t.workspace_id = NEW.workspace_id AND t.id = meant.id
            WHERE t.merged_into IS NOT NULL
        )
        SELECT 1 FROM meant WHERE id = NEW.id
    ) THEN
        RAISE EXCEPTION 'tags cannot mean each other in a circle'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'tags_end_somewhere';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER keep_tags BEFORE INSERT OR UPDATE OF merged_into, keeper_id ON tags
    FOR EACH ROW EXECUTE FUNCTION keep_tags();


-- Tasks

ALTER TABLE tasks
    -- The task that this one is a part of. Stays while that one is deleted.
    ADD COLUMN whole_id bigint,
    ADD COLUMN is_part boolean NOT NULL GENERATED ALWAYS AS (whole_id IS NOT NULL) STORED,
    ADD COLUMN whole_is_part boolean
        GENERATED ALWAYS AS (CASE WHEN whole_id IS NOT NULL THEN false END) STORED,
    -- Nothing for a deleted task, whose status can be deleted after it.
    ADD COLUMN stage_is_there boolean
        GENERATED ALWAYS AS (CASE WHEN deleted_at IS NULL THEN true END) STORED,
    -- `day`, `work_day`, `week`, `two_weeks`, `month:` and a day, or
    -- `weekdays:` and seven bits.
    ADD COLUMN repeat text,
    -- Kept by a trigger below.
    ADD COLUMN finished_at timestamptz,
    -- The last time it went from one owner to another.
    ADD COLUMN handed_from bigint,
    ADD COLUMN handed_to bigint,
    ADD COLUMN handed_at timestamptz,
    -- The highest place that a comment, and an entry in the history, ever had.
    ADD COLUMN last_comment bigint NOT NULL DEFAULT 0 CHECK (last_comment >= 0),
    ADD COLUMN last_change integer NOT NULL DEFAULT 0 CHECK (last_change >= 0),
    -- The living comments. Kept by a trigger below.
    ADD COLUMN comment_count integer NOT NULL DEFAULT 0 CHECK (comment_count >= 0),
    ADD CONSTRAINT a_repeat_has_a_day CHECK (repeat ~ '^(day|work_day|week|two_weeks'
        '|month:([1-9]|[12][0-9]|3[01])|weekdays:([1-9]|[1-9][0-9]|1[01][0-9]|12[0-7]))$'),
    ADD CONSTRAINT a_handoff_is_whole
        CHECK (num_nonnulls(handed_from, handed_to, handed_at) IN (0, 3)),
    ADD CONSTRAINT tasks_by_part UNIQUE (workspace_id, project_id, id, is_part),
    -- One level, in one project: a part has no parts. Checked at the end of a
    -- statement, so that one can move a task with its parts.
    ADD CONSTRAINT a_whole_is_no_part
        FOREIGN KEY (workspace_id, project_id, whole_id, whole_is_part)
        REFERENCES tasks (workspace_id, project_id, id, is_part),
    ADD CONSTRAINT a_task_has_a_living_stage
        FOREIGN KEY (workspace_id, project_id, stage_id, stage_is_there)
        REFERENCES stages (workspace_id, project_id, id, is_there),
    ADD FOREIGN KEY (workspace_id, handed_from) REFERENCES members (workspace_id, id),
    ADD FOREIGN KEY (workspace_id, handed_to) REFERENCES members (workspace_id, id);

CREATE INDEX parts_of_task ON tasks (workspace_id, whole_id) WHERE whole_id IS NOT NULL;
CREATE INDEX tasks_of_stage ON tasks (workspace_id, project_id, stage_id);
CREATE INDEX tasks_to_forget ON tasks (deleted_at) WHERE deleted_at IS NOT NULL;

-- When older work was finished is not known. The day it was made is as good as
-- what the history says of it.
UPDATE tasks SET finished_at = created_at FROM stages
WHERE stages.workspace_id = tasks.workspace_id AND stages.id = tasks.stage_id
    AND stages.kind = 'done';

CREATE FUNCTION tell_when_finished() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF 'done' = (
        SELECT kind FROM stages WHERE workspace_id = NEW.workspace_id AND id = NEW.stage_id
    ) THEN
        NEW.finished_at := coalesce(NEW.finished_at, date_trunc('milliseconds', now()));
    ELSE
        NEW.finished_at := NULL;
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER tell_when_finished BEFORE INSERT OR UPDATE OF stage_id, finished_at ON tasks
    FOR EACH ROW EXECUTE FUNCTION tell_when_finished();

-- Every key that a task has or had. Filled by the trigger below, so that a key
-- never means another task.
CREATE TABLE task_keys (
    workspace_id bigint NOT NULL,
    project_id bigint NOT NULL,
    number integer NOT NULL CHECK (number > 0),
    task_id bigint NOT NULL,
    -- When it last moved away, for the order of old keys.
    left_at timestamptz,
    -- Its status when it left, and the one that it got instead.
    left_stage_id bigint,
    landed_stage_id bigint,
    PRIMARY KEY (workspace_id, project_id, number),
    -- A task that comes back gets its old number.
    CONSTRAINT one_number_for_a_task UNIQUE (workspace_id, project_id, task_id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE
);

CREATE INDEX keys_of_task ON task_keys (workspace_id, task_id);

INSERT INTO task_keys (workspace_id, project_id, number, task_id)
SELECT workspace_id, project_id, number, id FROM tasks;

CREATE FUNCTION keep_keys() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO task_keys (workspace_id, project_id, number, task_id)
    VALUES (NEW.workspace_id, NEW.project_id, NEW.number, NEW.id)
    ON CONFLICT (workspace_id, project_id, number) DO NOTHING;
    IF NEW.id <> (
        SELECT task_id FROM task_keys
        WHERE workspace_id = NEW.workspace_id AND project_id = NEW.project_id
            AND number = NEW.number
    ) THEN
        RAISE EXCEPTION 'a key means one task for good'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'a_key_means_one_task';
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER keep_keys AFTER INSERT OR UPDATE OF project_id, number ON tasks
    FOR EACH ROW EXECUTE FUNCTION keep_keys();

-- Which tasks lost their status when it was deleted, to give it back.
CREATE TABLE stage_leavers (
    workspace_id bigint NOT NULL,
    stage_id bigint NOT NULL,
    task_id bigint NOT NULL,
    into_id bigint NOT NULL,
    PRIMARY KEY (workspace_id, stage_id, task_id),
    FOREIGN KEY (workspace_id, stage_id) REFERENCES stages (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, into_id) REFERENCES stages (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE
);

CREATE INDEX left_stages_of_task ON stage_leavers (workspace_id, task_id);
CREATE INDEX stages_left_for ON stage_leavers (workspace_id, into_id);

CREATE TABLE task_helpers (
    workspace_id bigint NOT NULL,
    task_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- Of the whole workspace, so that the later one always has the higher one.
    place bigint GENERATED ALWAYS AS IDENTITY,
    PRIMARY KEY (workspace_id, task_id, member_id),
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id)
);

CREATE TABLE task_tags (
    workspace_id bigint NOT NULL,
    task_id bigint NOT NULL,
    -- As it was put there. What it means now is in `tags`.
    tag_id bigint NOT NULL,
    rank bigint NOT NULL,
    PRIMARY KEY (workspace_id, task_id, tag_id),
    UNIQUE (workspace_id, task_id, rank) DEFERRABLE INITIALLY IMMEDIATE,
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, tag_id) REFERENCES tags (workspace_id, id)
);

CREATE INDEX tasks_with_tag ON task_tags (workspace_id, tag_id);

CREATE TABLE task_values (
    workspace_id bigint NOT NULL,
    task_id bigint NOT NULL,
    -- Can be of a project that the task left. Then nobody sees it until the task
    -- comes back.
    field_id bigint NOT NULL,
    kind text NOT NULL,
    words text,
    -- In thousandths.
    amount bigint,
    option_id bigint,
    day date,
    person_id bigint,
    CONSTRAINT a_value_fits_its_kind CHECK (
        num_nonnulls(words, amount, option_id, day, person_id)
            = CASE kind WHEN 'checkbox' THEN 0 ELSE 1 END
        AND CASE kind
            WHEN 'text' THEN words <> '' AND length(words) <= 500
            WHEN 'number' THEN amount IS NOT NULL
            WHEN 'choice' THEN option_id IS NOT NULL
            WHEN 'date' THEN day IS NOT NULL
            WHEN 'person' THEN person_id IS NOT NULL
            ELSE true
        END IS TRUE
    ),
    PRIMARY KEY (workspace_id, task_id, field_id),
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE,
    CONSTRAINT a_value_has_the_kind_of_its_field FOREIGN KEY (workspace_id, field_id, kind)
        REFERENCES fields (workspace_id, id, kind) ON DELETE CASCADE,
    CONSTRAINT an_option_is_one_of_the_field FOREIGN KEY (workspace_id, field_id, option_id)
        REFERENCES field_options (workspace_id, field_id, id),
    FOREIGN KEY (workspace_id, person_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX values_of_field ON task_values (workspace_id, field_id, option_id);

CREATE TABLE task_steps (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    task_id bigint NOT NULL,
    text text NOT NULL,
    is_done boolean NOT NULL DEFAULT false,
    owner_id bigint,
    due_on date,
    due_minute smallint CHECK (due_minute BETWEEN 0 AND 1439),
    -- One order in a task, in which deleted ones keep their place.
    rank bigint NOT NULL,
    deleted_at timestamptz,
    CONSTRAINT a_step_says_something CHECK (text <> '' AND length(text) <= 500),
    CHECK (due_minute IS NULL OR due_on IS NOT NULL),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, task_id, rank) DEFERRABLE INITIALLY IMMEDIATE,
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, owner_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX steps_to_forget ON task_steps (deleted_at) WHERE deleted_at IS NOT NULL;

-- At most one for a pair, with the lower number first.
CREATE TABLE task_relations (
    workspace_id bigint NOT NULL,
    low_id bigint NOT NULL,
    high_id bigint NOT NULL,
    kind text NOT NULL CHECK (kind IN ('low_blocks', 'high_blocks', 'related')),
    CONSTRAINT one_relation_for_a_pair PRIMARY KEY (workspace_id, low_id, high_id),
    CONSTRAINT the_lower_one_is_first CHECK (low_id < high_id),
    FOREIGN KEY (workspace_id, low_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, high_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE
);

CREATE INDEX relations_of_the_higher ON task_relations (workspace_id, high_id);

-- What came after a finished task. An index says that there is only one.
CREATE TABLE follow_ups (
    workspace_id bigint NOT NULL,
    finished_id bigint NOT NULL,
    next_id bigint NOT NULL,
    -- The parts that were made with it.
    part_ids bigint[] NOT NULL,
    -- Goes back to the finished task if that one is opened again.
    repeat text NOT NULL,
    -- The finished one was opened again, which deleted the next one. Kept for
    -- when that one is restored.
    is_over boolean NOT NULL DEFAULT false,
    CONSTRAINT one_task_before_the_next PRIMARY KEY (workspace_id, next_id),
    CONSTRAINT nothing_follows_itself CHECK (finished_id <> next_id),
    FOREIGN KEY (workspace_id, finished_id) REFERENCES tasks (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, next_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX one_follow_up_for_a_task ON follow_ups (workspace_id, finished_id)
    WHERE NOT is_over;
CREATE INDEX every_follow_up_of_task ON follow_ups (workspace_id, finished_id);


-- Comments

CREATE TABLE comments (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    task_id bigint NOT NULL,
    position bigint NOT NULL CHECK (position > 0),
    author_id bigint NOT NULL,
    sent_at timestamptz NOT NULL,
    body text NOT NULL CHECK (length(body) <= 20000),
    is_edited boolean NOT NULL DEFAULT false,
    -- Another comment on the same task. May be gone.
    answers_id bigint,
    -- One in a line, as in `messages`.
    file_names text NOT NULL DEFAULT '',
    deleted_at timestamptz,
    searched text GENERATED ALWAYS AS (folded(body || E'\n' || file_names)) STORED,
    CONSTRAINT a_comment_says_something CHECK (body <> '' OR file_names <> ''),
    CONSTRAINT a_comment_answers_an_older_one CHECK (answers_id <> id),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, task_id, id),
    UNIQUE (workspace_id, task_id, position),
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, author_id) REFERENCES members (workspace_id, id),
    CONSTRAINT an_answer_stays_on_its_task FOREIGN KEY (workspace_id, task_id, answers_id)
        REFERENCES comments (workspace_id, task_id, id) ON DELETE SET NULL (answers_id)
);

CREATE INDEX comments_by_word ON comments USING gin (searched gin_trgm_ops)
    WHERE deleted_at IS NULL;
CREATE INDEX comments_by_time ON comments (workspace_id, sent_at, id) WHERE deleted_at IS NULL;
CREATE INDEX answers_to_comment ON comments (workspace_id, task_id, answers_id)
    WHERE answers_id IS NOT NULL;
CREATE INDEX comments_to_forget ON comments (deleted_at) WHERE deleted_at IS NOT NULL;

CREATE FUNCTION count_comments() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE tasks SET comment_count = comment_count
        + CASE WHEN TG_OP <> 'DELETE' AND NEW.deleted_at IS NULL THEN 1 ELSE 0 END
        - CASE WHEN TG_OP <> 'INSERT' AND OLD.deleted_at IS NULL THEN 1 ELSE 0 END
    WHERE workspace_id = coalesce(NEW.workspace_id, OLD.workspace_id)
        AND id = coalesce(NEW.task_id, OLD.task_id);
    RETURN NULL;
END
$$;

CREATE TRIGGER count_comments AFTER INSERT OR DELETE OR UPDATE OF deleted_at ON comments
    FOR EACH ROW EXECUTE FUNCTION count_comments();

CREATE TABLE comment_reactions (
    workspace_id bigint NOT NULL,
    comment_id bigint NOT NULL,
    member_id bigint NOT NULL,
    -- As in `reactions`.
    emoji text NOT NULL,
    custom_id bigint,
    at timestamptz NOT NULL,
    CONSTRAINT an_emoji_has_a_kind CHECK (
        CASE
            WHEN emoji LIKE 'custom:%' THEN emoji = 'custom:' || custom_id IS TRUE
            ELSE custom_id IS NULL
                AND emoji ~ '^(drawn:(agree|love|done|seen|celebrate|funny)|plain:.{1,16})$'
        END
    ),
    PRIMARY KEY (workspace_id, comment_id, emoji, member_id),
    FOREIGN KEY (workspace_id, comment_id) REFERENCES comments (workspace_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, custom_id) REFERENCES emoji (workspace_id, id)
);


-- Files

ALTER TABLE files
    DROP CONSTRAINT files_purpose_check,
    DROP CONSTRAINT a_photo_is_small,
    ADD CONSTRAINT files_purpose_check CHECK (purpose IN ('message', 'task', 'photo', 'emoji')),
    ADD CONSTRAINT a_photo_is_small CHECK (
        purpose IN ('message', 'task')
        OR size <= 524288 AND (finished_at IS NULL OR format IS NOT NULL)
            AND coalesce(width, 1) <= 1024 AND coalesce(height, 1) <= 1024
    );

-- Those of a task itself, and those of the comments on it.
CREATE TABLE task_files (
    workspace_id bigint NOT NULL,
    task_id bigint NOT NULL,
    file_id bigint NOT NULL,
    file_use text GENERATED ALWAYS AS ('task') STORED,
    comment_id bigint,
    -- In a comment from 0 on. On the task itself every later one is higher.
    place integer NOT NULL CHECK (place >= 0),
    added_by bigint NOT NULL,
    added_at timestamptz NOT NULL,
    -- Came with a duplicate, or with the next task of a series.
    is_copy boolean NOT NULL DEFAULT false,
    -- It can come back for 30 days.
    removed_at timestamptz,
    CONSTRAINT only_a_task_gets_a_copy CHECK (comment_id IS NULL OR NOT is_copy),
    PRIMARY KEY (workspace_id, task_id, file_id),
    CONSTRAINT one_place_for_a_file UNIQUE NULLS NOT DISTINCT
        (workspace_id, task_id, comment_id, place),
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE,
    CONSTRAINT a_file_goes_with_its_comment FOREIGN KEY (workspace_id, task_id, comment_id)
        REFERENCES comments (workspace_id, task_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, added_by) REFERENCES members (workspace_id, id),
    -- Without a cascade: a file that a task holds cannot go.
    FOREIGN KEY (workspace_id, file_id, file_use) REFERENCES files (workspace_id, id, ready_for)
);

-- Added once. Everywhere else it is a copy.
CREATE UNIQUE INDEX one_task_for_a_file ON task_files (workspace_id, file_id) WHERE NOT is_copy;
CREATE INDEX tasks_of_file ON task_files (workspace_id, file_id);
CREATE INDEX files_of_comment ON task_files (workspace_id, comment_id)
    WHERE comment_id IS NOT NULL;
CREATE INDEX task_files_to_forget ON task_files (removed_at) WHERE removed_at IS NOT NULL;


-- History

CREATE TABLE task_changes (
    workspace_id bigint NOT NULL,
    task_id bigint NOT NULL,
    -- From 1 on, with gaps where a change was taken back at once.
    number integer NOT NULL CHECK (number > 0),
    changed_by bigint NOT NULL,
    changed_at timestamptz NOT NULL,
    -- `Happened` of the protocol, before anyone's rights are applied. Every
    -- `KeyIn` in it also has the ID of the task.
    what jsonb NOT NULL,
    -- Whose private task it was at that moment. Nobody else reads the entry,
    -- also not after the task moved to where others see it.
    keeper_id bigint,
    CONSTRAINT a_change_says_what CHECK (jsonb_typeof(what -> 'what') IS NOT DISTINCT FROM 'string'),
    PRIMARY KEY (workspace_id, task_id, number),
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, changed_by) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, keeper_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX changes_by_time ON task_changes (workspace_id, changed_at DESC, task_id, number);

INSERT INTO task_changes (workspace_id, task_id, number, changed_by, changed_at, what, keeper_id)
SELECT t.workspace_id, t.id, 1, t.created_by, t.created_at, '{"what": "created"}', p.keeper_id
FROM tasks t JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id;
UPDATE tasks SET last_change = 1;


-- Templates

CREATE TABLE templates (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    project_id bigint NOT NULL,
    name text NOT NULL,
    -- A list of `TaskPlan` of the protocol. What it names can be gone.
    plans jsonb NOT NULL,
    deleted_at timestamptz,
    CONSTRAINT a_template_has_a_name CHECK (name <> '' AND length(name) <= 40),
    CONSTRAINT a_template_makes_something CHECK (
        CASE jsonb_typeof(plans)
            WHEN 'array' THEN jsonb_array_length(plans) BETWEEN 1 AND 500
            ELSE false
        END
    ),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
        ON DELETE CASCADE
);

CREATE UNIQUE INDEX one_template_with_a_name
    ON templates (workspace_id, project_id, folded(name))
    WHERE deleted_at IS NULL;


-- Messages about tasks

ALTER TABLE messages
    ADD COLUMN task_id bigint,
    -- It was sent to show the task, and stays about it.
    ADD COLUMN shares_task boolean NOT NULL DEFAULT false,
    -- What the task was called when it was shared.
    ADD COLUMN shared_key text,
    ADD COLUMN shared_title text,
    DROP CONSTRAINT a_message_says_something,
    DROP CONSTRAINT an_empty_one_holds_nothing,
    DROP CONSTRAINT a_line_is_only_a_line,
    ADD CONSTRAINT a_message_says_something CHECK (
        body <> '' OR file_names <> '' OR quote_author_id IS NOT NULL OR emptied_at IS NOT NULL
        OR line IS NOT NULL OR shares_task
    ),
    ADD CONSTRAINT an_empty_one_holds_nothing CHECK (
        emptied_at IS NULL
        OR deleted_at IS NOT NULL AND body = '' AND file_names = '' AND quote_author_id IS NULL
            AND task_id IS NULL AND NOT shares_task
    ),
    ADD CONSTRAINT a_line_is_only_a_line CHECK (
        line IS NULL
        OR thread_id IS NULL AND quote_author_id IS NULL AND file_names = '' AND reply_count = 0
            AND deleted_at IS NULL AND task_id IS NULL AND NOT shares_task
    ),
    -- Once the task is gone for good, so is its name.
    ADD CONSTRAINT a_shared_task_has_a_name CHECK (
        num_nonnulls(shared_key, shared_title)
            = CASE WHEN shares_task AND task_id IS NOT NULL THEN 2 ELSE 0 END
    ),
    -- Without an action: whatever removes a task takes it out of the messages
    -- first, together with its name.
    ADD FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id);

CREATE INDEX messages_about_task ON messages (workspace_id, task_id, sent_at, id)
    WHERE task_id IS NOT NULL;


-- What holds between several tables

-- Private tasks are never named outside of the project they are in: by no other
-- task, in no message, and by no tag that others do not know. Looks at the end
-- of the transaction, so the steps of one change can come in any order.
CREATE FUNCTION keep_private_tasks_apart() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    tasks_now bigint[];
BEGIN
    tasks_now := CASE TG_TABLE_NAME
        WHEN 'tasks' THEN ARRAY[(to_jsonb(NEW) ->> 'id')::bigint]
        WHEN 'task_relations' THEN ARRAY[(to_jsonb(NEW) ->> 'low_id')::bigint]
        ELSE ARRAY[(to_jsonb(NEW) ->> 'task_id')::bigint]
    END;
    IF EXISTS (
        SELECT 1 FROM task_relations r
            JOIN tasks low ON low.workspace_id = r.workspace_id AND low.id = r.low_id
            JOIN tasks high ON high.workspace_id = r.workspace_id AND high.id = r.high_id
            JOIN projects a ON a.workspace_id = r.workspace_id AND a.id = low.project_id
            JOIN projects b ON b.workspace_id = r.workspace_id AND b.id = high.project_id
        WHERE r.workspace_id = NEW.workspace_id
            AND (r.low_id = ANY (tasks_now) OR r.high_id = ANY (tasks_now))
            AND a.keeper_id IS DISTINCT FROM b.keeper_id
    ) THEN
        RAISE EXCEPTION 'a private task is related to no other'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'a_private_task_stays_among_private';
    END IF;
    IF EXISTS (
        SELECT 1 FROM messages m
            JOIN tasks t ON t.workspace_id = m.workspace_id AND t.id = m.task_id
            JOIN projects p ON p.workspace_id = m.workspace_id AND p.id = t.project_id
        WHERE m.workspace_id = NEW.workspace_id AND m.task_id = ANY (tasks_now)
            AND p.keeper_id IS NOT NULL
    ) THEN
        RAISE EXCEPTION 'no message is about a private task'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'a_private_task_is_never_talked_about';
    END IF;
    IF EXISTS (
        SELECT 1 FROM task_tags g
            JOIN tags ON tags.workspace_id = g.workspace_id AND tags.id = g.tag_id
            JOIN tasks t ON t.workspace_id = g.workspace_id AND t.id = g.task_id
            JOIN projects p ON p.workspace_id = g.workspace_id AND p.id = t.project_id
        WHERE g.workspace_id = NEW.workspace_id AND g.task_id = ANY (tasks_now)
            AND tags.keeper_id IS NOT NULL AND tags.keeper_id IS DISTINCT FROM p.keeper_id
    ) THEN
        RAISE EXCEPTION 'a private tag stands only on tasks of its keeper'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'a_private_tag_stays_private';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER keep_private_tasks_apart AFTER UPDATE OF project_id ON tasks
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (OLD.project_id <> NEW.project_id) EXECUTE FUNCTION keep_private_tasks_apart();
CREATE CONSTRAINT TRIGGER keep_private_tasks_apart AFTER INSERT ON task_relations
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION keep_private_tasks_apart();
CREATE CONSTRAINT TRIGGER keep_private_tasks_apart AFTER INSERT ON task_tags
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION keep_private_tasks_apart();
CREATE CONSTRAINT TRIGGER keep_private_tasks_apart AFTER INSERT OR UPDATE OF task_id ON messages
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (NEW.task_id IS NOT NULL) EXECUTE FUNCTION keep_private_tasks_apart();

-- A private task has nobody but its keeper on it.
CREATE FUNCTION keep_private_tasks_alone() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    task bigint := (CASE TG_TABLE_NAME
        WHEN 'tasks' THEN to_jsonb(NEW) ->> 'id' ELSE to_jsonb(NEW) ->> 'task_id' END)::bigint;
BEGIN
    IF EXISTS (
        SELECT 1 FROM tasks t
            JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
        WHERE t.workspace_id = NEW.workspace_id AND t.id = task AND p.keeper_id IS NOT NULL
            AND (
                t.owner_id <> p.keeper_id
                OR EXISTS (
                    SELECT 1 FROM task_helpers h
                    WHERE h.workspace_id = t.workspace_id AND h.task_id = t.id
                        AND h.member_id <> p.keeper_id
                )
                OR EXISTS (
                    SELECT 1 FROM task_steps s
                    WHERE s.workspace_id = t.workspace_id AND s.task_id = t.id
                        AND s.deleted_at IS NULL AND s.owner_id <> p.keeper_id
                )
            )
    ) THEN
        RAISE EXCEPTION 'nobody else is on a private task'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'a_private_task_has_one_person';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER keep_private_tasks_alone
    AFTER INSERT OR UPDATE OF project_id, owner_id ON tasks
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION keep_private_tasks_alone();
CREATE CONSTRAINT TRIGGER keep_private_tasks_alone AFTER INSERT ON task_helpers
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION keep_private_tasks_alone();
CREATE CONSTRAINT TRIGGER keep_private_tasks_alone
    AFTER INSERT OR UPDATE OF owner_id, deleted_at ON task_steps
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (NEW.owner_id IS NOT NULL) EXECUTE FUNCTION keep_private_tasks_alone();

-- Living tasks never wait for each other in a circle. A deleted one holds
-- nothing up, so its relations are looked at again when it comes back.
CREATE FUNCTION keep_out_of_circles() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    starts bigint[] := CASE TG_TABLE_NAME
        WHEN 'tasks' THEN ARRAY[(to_jsonb(NEW) ->> 'id')::bigint]
        ELSE ARRAY[(to_jsonb(NEW) ->> 'low_id')::bigint, (to_jsonb(NEW) ->> 'high_id')::bigint]
    END;
BEGIN
    IF EXISTS (
        WITH RECURSIVE waits (start, id) AS (
            SELECT start, start FROM unnest(starts) AS start
                JOIN tasks t ON t.workspace_id = NEW.workspace_id AND t.id = start
                    AND t.deleted_at IS NULL
            UNION
            SELECT waits.start, blocker.id
            FROM waits
                CROSS JOIN LATERAL (
                    SELECT high_id AS id FROM task_relations
                    WHERE workspace_id = NEW.workspace_id AND low_id = waits.id
                        AND kind = 'high_blocks'
                    UNION ALL
                    SELECT low_id FROM task_relations
                    WHERE workspace_id = NEW.workspace_id AND high_id = waits.id
                        AND kind = 'low_blocks'
                ) AS blocker
                JOIN tasks t ON t.workspace_id = NEW.workspace_id AND t.id = blocker.id
                    AND t.deleted_at IS NULL
        )
        SELECT 1 FROM waits
            CROSS JOIN LATERAL (
                SELECT high_id AS id FROM task_relations
                WHERE workspace_id = NEW.workspace_id AND low_id = waits.id
                    AND kind = 'high_blocks'
                UNION ALL
                SELECT low_id FROM task_relations
                WHERE workspace_id = NEW.workspace_id AND high_id = waits.id
                    AND kind = 'low_blocks'
            ) AS blocker
        WHERE blocker.id = waits.start
    ) THEN
        RAISE EXCEPTION 'tasks do not wait for each other in a circle'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'nothing_waits_for_itself';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER keep_out_of_circles AFTER INSERT OR UPDATE OF kind ON task_relations
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (NEW.kind <> 'related') EXECUTE FUNCTION keep_out_of_circles();
CREATE CONSTRAINT TRIGGER keep_out_of_circles AFTER UPDATE OF deleted_at ON tasks
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (OLD.deleted_at IS NOT NULL AND NEW.deleted_at IS NULL)
    EXECUTE FUNCTION keep_out_of_circles();


-- Answers and events

ALTER TABLE commands
    -- A list of `ReplacedTag` of the protocol, if there were any.
    ADD COLUMN replaced_tags jsonb,
    ADD CONSTRAINT only_an_accepted_one_replaces_tags CHECK (
        replaced_tags IS NULL
        OR refused_reason IS NULL AND jsonb_typeof(replaced_tags) = 'array'
    );

ALTER TABLE events
    DROP CONSTRAINT events_kind_check,
    ADD CONSTRAINT events_kind_check CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'thread_mark', 'pin',
        'saved', 'emoji', 'project', 'task', 'tag', 'comment', 'template', 'access'
    ));

-- Everyone has a private project from now on, and tasks have more to say, but no
-- event tells of it. A new epoch makes every copy load again, whichever version
-- of the application wrote it. What waits in a queue stays there.
UPDATE server_state SET epoch = decode(replace(gen_random_uuid()::text, '-', ''), 'hex');
