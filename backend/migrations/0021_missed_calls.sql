-- Whoever missed a call finds it in their inbox. Sections 49 and 72 of
-- `docs/ARCHITECTURE.md`. Its item is about the line of the call, in a class of
-- its own.

ALTER TABLE inbox_items
    DROP CONSTRAINT an_item_is_about_one_thing,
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
            WHEN reason = 'missed_call' THEN message_id IS NOT NULL AND comment_id IS NULL
            WHEN reason IN ('mention', 'reply', 'reaction')
                THEN num_nonnulls(message_id, comment_id) = 1
            ELSE false
        END
    );
