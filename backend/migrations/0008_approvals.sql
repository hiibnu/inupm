-- Requests for approval. Only whoever asked and the approvers may read one.
-- Sections 85 to 87 of docs/ARCHITECTURE.md.

CREATE TABLE approvals (
    workspace_id bigint NOT NULL,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    asked_by bigint NOT NULL,
    asked_at timestamptz NOT NULL,
    kind text NOT NULL CHECK (kind IN ('leave', 'purchase', 'document', 'other')),
    -- Of a leave, in days since 1970.
    from_day integer CHECK (from_day BETWEEN 0 AND 100000),
    to_day integer CHECK (to_day BETWEEN 0 AND 100000),
    -- Of a purchase, in thousandths of a rupiah.
    amount bigint CHECK (amount > 0),
    -- As long as in `limits` of the protocol, like the note and the reasons.
    title text NOT NULL CHECK (title <> '' AND char_length(title) <= 120),
    note text NOT NULL CHECK (char_length(note) <= 2000),
    is_in_order boolean NOT NULL,
    task_id bigint,
    card_id bigint,
    is_withdrawn boolean NOT NULL DEFAULT false,
    -- Follows from the answers and the withdrawal.
    is_waiting boolean NOT NULL DEFAULT true,
    -- What it needs over the wire at most, without its approvers.
    wire_size integer NOT NULL
        GENERATED ALWAYS AS (500 + wire_bytes(title) + wire_bytes(note)) STORED,
    CONSTRAINT a_kind_has_its_details CHECK (
        num_nonnulls(from_day, to_day) = CASE kind WHEN 'leave' THEN 2 ELSE 0 END
        AND (amount IS NOT NULL) = (kind = 'purchase')
    ),
    CONSTRAINT it_ends_after_it_starts CHECK (from_day <= to_day),
    CONSTRAINT a_withdrawn_one_does_not_wait CHECK (NOT (is_withdrawn AND is_waiting)),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, asked_by) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, task_id) REFERENCES tasks (workspace_id, id)
        ON DELETE SET NULL (task_id),
    FOREIGN KEY (workspace_id, card_id) REFERENCES messages (workspace_id, id)
        ON DELETE SET NULL (card_id)
);

CREATE INDEX approvals_of_member ON approvals (workspace_id, asked_by, asked_at);
CREATE INDEX approvals_of_task ON approvals (workspace_id, task_id) WHERE task_id IS NOT NULL;
CREATE UNIQUE INDEX one_approval_of_a_card ON approvals (workspace_id, card_id)
    WHERE card_id IS NOT NULL;

CREATE TABLE approval_people (
    workspace_id bigint NOT NULL,
    approval_id bigint NOT NULL,
    member_id bigint NOT NULL,
    place integer NOT NULL CHECK (place > 0),
    -- All three, or none without an answer.
    is_yes boolean,
    reason text CHECK (char_length(reason) <= 1000),
    answered_at timestamptz,
    wire_size integer NOT NULL
        GENERATED ALWAYS AS (200 + coalesce(wire_bytes(reason), 0)) STORED,
    CONSTRAINT an_answer_is_whole CHECK (num_nonnulls(is_yes, reason, answered_at) IN (0, 3)),
    CONSTRAINT a_no_has_a_reason CHECK (is_yes OR reason <> ''),
    PRIMARY KEY (workspace_id, approval_id, member_id),
    UNIQUE (workspace_id, approval_id, place),
    FOREIGN KEY (workspace_id, approval_id)
        REFERENCES approvals (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, member_id) REFERENCES members (workspace_id, id)
);

CREATE INDEX approvals_for_member ON approval_people (workspace_id, member_id);

-- The card says only that somebody asks.
ALTER TABLE messages
    ADD COLUMN asks_approval boolean NOT NULL DEFAULT false,
    DROP CONSTRAINT a_message_says_something,
    DROP CONSTRAINT an_empty_one_holds_nothing,
    ADD CONSTRAINT a_message_says_something CHECK (
        body <> '' OR file_names <> '' OR quote_author_id IS NOT NULL OR emptied_at IS NOT NULL
        OR line IS NOT NULL OR shares_task OR asks_approval
    ),
    ADD CONSTRAINT an_empty_one_holds_nothing CHECK (
        emptied_at IS NULL
        OR deleted_at IS NOT NULL AND body = '' AND file_names = '' AND quote_author_id IS NULL
            AND task_id IS NULL AND NOT shares_task AND NOT asks_approval
    ),
    ADD CONSTRAINT a_line_asks_nothing CHECK (line IS NULL OR NOT asks_approval);

ALTER TABLE inbox_items
    ADD COLUMN approval_id bigint,
    DROP CONSTRAINT an_item_is_about_one_thing,
    ADD CONSTRAINT an_item_is_about_one_thing CHECK (
        CASE
            WHEN reason IN ('approval', 'answered')
                THEN approval_id IS NOT NULL AND num_nonnulls(message_id, task_id, comment_id) = 0
            WHEN approval_id IS NOT NULL THEN false
            WHEN reason IN ('assigned', 'due', 'overdue')
                THEN task_id IS NOT NULL AND message_id IS NULL AND comment_id IS NULL
            WHEN reason = 'comment' THEN comment_id IS NOT NULL AND message_id IS NULL
            WHEN reason IN ('mention', 'reply', 'reaction')
                THEN num_nonnulls(message_id, comment_id) = 1
            ELSE false
        END
    ),
    DROP CONSTRAINT one_item_for_one_thing,
    ADD CONSTRAINT one_item_for_one_thing UNIQUE NULLS NOT DISTINCT
        (workspace_id, member_id, class, message_id, task_id, comment_id, approval_id),
    ADD FOREIGN KEY (workspace_id, approval_id) REFERENCES approvals (workspace_id, id)
        ON DELETE CASCADE;

CREATE INDEX items_of_approval ON inbox_items (workspace_id, approval_id)
    WHERE approval_id IS NOT NULL;

CREATE OR REPLACE VIEW known_items AS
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
    i.approval_id
FROM inbox_items i
    LEFT JOIN messages m ON m.workspace_id = i.workspace_id AND m.id = i.message_id
    LEFT JOIN tasks t ON t.workspace_id = i.workspace_id AND t.id = i.task_id
    LEFT JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
    LEFT JOIN comments c ON c.workspace_id = i.workspace_id AND c.id = i.comment_id;

ALTER TABLE events
    DROP CONSTRAINT events_kind_check,
    ADD CONSTRAINT events_kind_check CHECK (kind IN (
        'workspace', 'member', 'conversation', 'message', 'read_mark', 'thread_mark', 'pin',
        'saved', 'emoji', 'project', 'task', 'tag', 'comment', 'template', 'access', 'team',
        'chat_choice', 'settings', 'section', 'saved_view', 'chat_draft', 'thread_draft',
        'task_draft', 'scheduled', 'inbox_item', 'call', 'meeting', 'approval'
    )),
    DROP CONSTRAINT only_personal_ones_name_a_member,
    ADD CONSTRAINT only_personal_ones_name_a_member CHECK (
        kind = 'task' OR (kind IN (
            'read_mark', 'thread_mark', 'saved', 'access', 'chat_choice', 'settings', 'section',
            'saved_view', 'chat_draft', 'thread_draft', 'task_draft', 'scheduled', 'inbox_item',
            'approval'
        )) = (member_id IS NOT NULL)
    );
