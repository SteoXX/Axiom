-- Recovery diagnostics refer to existing intent identities. They never grant
-- permission to start, retry, acknowledge or release an operation.
CREATE TABLE IF NOT EXISTS recovery_notices (
    target TEXT PRIMARY KEY,
    project_id TEXT,
    state TEXT NOT NULL
) STRICT;

-- A routine workflow refresh can also settle a recovery. Hide an observation
-- once its original operation is no longer waiting, even if that refresh and
-- the Inbox did not run in the same process or transaction.
CREATE VIEW IF NOT EXISTS visible_recovery_notices AS
WITH classified AS (
SELECT n.*, CASE target.key
    WHEN 'Clarification' THEN EXISTS (
        SELECT 1 FROM (SELECT state FROM clarifications ORDER BY revision DESC LIMIT 1) c
        WHERE json_extract(c.state,'$.id')=json_extract(n.target,'$.Clarification[0]')
        AND json_extract(c.state,'$.phase') IN ('Launching','Asking','Sending','Finishing')
        AND CASE WHEN json_extract(c.state,'$.phase') IN ('Launching','Asking')
            THEN json_extract(c.state,'$.id') ELSE json_extract(c.state,'$.answer_key')
            END=json_extract(n.target,'$.Clarification[1]')
    )
    WHEN 'Implementation' THEN (
        SELECT CASE
            WHEN json_extract(f.state,'$.phase') IN ('Preparing','Registering','Launching','Removing')
                OR json_extract(f.state,'$.binding.status')='Running'
                OR json_extract(f.state,'$.implementation.stage') IN ('Committing','Committed','Testing')
                THEN 1
            WHEN json_extract(f.state,'$.implementation.stage')='Worker'
                AND json_extract(f.state,'$.phase')='Bound'
                AND json_extract(f.state,'$.binding.status')='Completed'
                AND json_extract(f.state,'$.cancelled')=0 THEN 1
            WHEN json_extract(f.state,'$.implementation.stage')='Stale' THEN 2
        END FROM (SELECT state FROM features ORDER BY revision DESC LIMIT 1) f
        WHERE json_extract(f.state,'$.id')=target.value
    )
    WHEN 'Draft' THEN EXISTS (
        SELECT 1 FROM (SELECT state FROM features ORDER BY revision DESC LIMIT 1) f
        WHERE json_extract(f.state,'$.id')=target.value
        AND json_extract(f.state,'$.delivery.state') IN ('Pushing','Creating')
    )
    WHEN 'Planning' THEN EXISTS (
        SELECT 1 FROM planning p WHERE p.run_id=json_extract(target.value,'$[0]')
        AND p.plan_id=json_extract(target.value,'$[1]')
        AND json_extract(p.state,'$.revision')=json_extract(target.value,'$[2]')
        AND p.sequence=(SELECT max(sequence) FROM planning WHERE run_id=p.run_id)
        AND json_extract(p.state,'$.state') IN ('Launching','Running','NativePending')
    )
    WHEN 'Worker' THEN (
        SELECT CASE
            WHEN json_type(task.value,'$.state.Active')='object' THEN 1
            WHEN json_extract(task.value,'$.state')='Failed' THEN 2
        END FROM current_schedules s, json_each(s.state,'$.tasks') task
        WHERE s.run_id=json_extract(target.value,'$[0]')
        AND json_extract(task.value,'$.operation')=json_extract(target.value,'$[1]')
    )
    WHEN 'Review' THEN EXISTS (
        SELECT 1 FROM current_reviews r WHERE r.run_id=json_extract(target.value,'$[0]')
        AND r.operation=json_extract(target.value,'$[1]')
        AND json_extract(r.state,'$.stage') IN ('Launching','Running')
    )
    WHEN 'Publication' THEN EXISTS (
        SELECT 1 FROM current_publications p JOIN active_publications a USING(run_id,repository)
        WHERE p.run_id=json_extract(target.value,'$[0]')
        AND p.repository=json_extract(target.value,'$[1]')
        AND p.operation=json_extract(target.value,'$[2]')
    )
    ELSE 0
END AS visibility FROM recovery_notices n, json_each(n.target) target
)
-- An invalidated result can be dismissed. It can never become current by
-- restoring a file, clicking a status check or clearing a diagnostic.
SELECT target, project_id, state, visibility=2 AS terminal
FROM classified WHERE visibility IN (1,2);
PRAGMA user_version=18;
