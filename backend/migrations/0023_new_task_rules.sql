-- Rules that wait for a new task. Section 102 of docs/ARCHITECTURE.md.

ALTER TABLE rules DROP CONSTRAINT a_plan_has_a_trigger, ADD CONSTRAINT a_plan_has_a_trigger CHECK (
    plan IS NULL OR coalesce(CASE plan -> 'trigger' ->> 'when'
        WHEN 'created' THEN project_id IS NOT NULL
        WHEN 'stage' THEN project_id IS NOT NULL
        WHEN 'late' THEN project_id IS NOT NULL
        WHEN 'tagged' THEN project_id IS NOT NULL
        WHEN 'words' THEN conversation_id IS NOT NULL
        WHEN 'joined' THEN conversation_id IS NOT NULL
        WHEN 'time' THEN true
    END, false)
);
