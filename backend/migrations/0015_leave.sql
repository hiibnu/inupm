-- Types of leave, and who is away. Section 113 of docs/ARCHITECTURE.md.

ALTER TABLE approvals
    -- Nothing if an application asked that knows no types.
    ADD COLUMN leave_type text CHECK (leave_type IN ('annual', 'sick', 'permit', 'unpaid')),
    ADD CONSTRAINT only_a_leave_has_a_type CHECK (leave_type IS NULL OR kind = 'leave');

CREATE INDEX leaves_by_day ON approvals (workspace_id, to_day) WHERE leave_type IS NOT NULL;

-- What others may know of a leave that was approved: who, and on which days.
-- Without a type nobody told whoever asked that others would see it. A day more
-- than needed, because the days of a workspace are not those of UTC.
CREATE VIEW leaves_ahead AS
SELECT q.workspace_id, q.asked_by AS member_id, q.from_day, q.to_day
FROM approvals q
WHERE q.leave_type IS NOT NULL AND NOT q.is_withdrawn AND NOT q.is_waiting
    AND q.to_day >= (now() AT TIME ZONE 'UTC')::date - date '1970-01-01' - 1
    AND NOT EXISTS (
        SELECT 1 FROM approval_people p
        WHERE p.workspace_id = q.workspace_id AND p.approval_id = q.id AND p.is_yes IS false
    );
