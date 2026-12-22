-- Count decisions on transitions only. An automatic endorsement is not
-- a human approval. A queued retry withdrawn before a grant is not a retry.
WITH scope AS (
    SELECT substr(r.run_id,-36) AS run, json_extract(q.intent,'$.workflow') AS workflow
    FROM requests q JOIN runs r USING(request_id) WHERE q.project_id=?1
), plans AS (
    SELECT run FROM scope WHERE workflow='Planning'
), edits AS (
    SELECT p.run_id AS run,p.state AS before,n.state AS after,
           json_extract(p.state,'$.state') AS previous,json_extract(n.state,'$.state') AS current
    FROM plans b JOIN planning p ON p.run_id=b.run
    JOIN planning n ON n.run_id=p.run_id AND n.sequence=p.sequence+1
), grants AS (
    SELECT s.run_id AS run, json_extract(t.value,'$.id') AS task,
           json_extract(t.value,'$.attempts') AS attempt
    FROM plans b JOIN schedules s ON s.run_id=b.run
    JOIN json_each(s.state,'$.tasks') t ON json_extract(t.value,'$.operation')=s.operation
    WHERE s.kind='Grant'
), actions(run,interventions,approvals,retries,fixes) AS (
    SELECT run,1,0,0,0 FROM edits WHERE
        json_type(after,'$.state.Clarified')='object'
        OR (previous='Review' AND current='Review' AND (
            json_extract(after,'$.revision')>json_extract(before,'$.revision')
            OR json_extract(after,'$.workspace.plan.disposition')='Declined'))
        OR (previous='NativePending' AND json_type(before,'$.binding')='object'
            AND json_extract(before,'$.binding.thread')=json_extract(after,'$.binding.thread')
            AND json_extract(before,'$.binding.turn')=json_extract(after,'$.binding.turn')
            AND json_extract(before,'$.revision')=json_extract(after,'$.revision')
            AND (current IN ('Running','Review') OR json_type(after,'$.state.Product') IS NOT NULL
                 OR json_type(after,'$.state.NonExecutable') IS NOT NULL
                 OR json_type(after,'$.state.NeedsInput') IS NOT NULL
                 OR json_type(after,'$.state.Options') IS NOT NULL))
    UNION ALL
    SELECT run,0,1,0,0 FROM edits WHERE previous='Review' AND current='Review'
        AND json_extract(before,'$.workspace.plan.disposition')='Awaiting'
        AND json_extract(after,'$.workspace.plan.disposition')='Approved'
    UNION ALL
    SELECT b.run,1,0,0,0 FROM plans b JOIN budget_decisions d ON d.run_id=b.run
    JOIN budget_answers a ON a.decision=d.id
    UNION ALL
    SELECT b.run,1,0,0,0 FROM plans b JOIN review_events r ON r.run_id=b.run
    JOIN review_events n ON n.run_id=r.run_id AND n.revision=r.revision+1
    WHERE n.operation=r.operation AND json_extract(r.state,'$.stage')='Reviewed'
        AND json_extract(r.state,'$.findings')!=json_extract(n.state,'$.findings')
    UNION ALL
    SELECT b.run,1,0,0,0 FROM plans b JOIN schedules s ON s.run_id=b.run WHERE s.kind='Retry'
    UNION ALL
    SELECT b.run,1,0,0,0 FROM plans b JOIN run_inputs i ON i.run_id=b.run
    WHERE i.origin='Operator' AND i.action='RecoverVerification'
    UNION ALL
    SELECT run,0,0,1,0 FROM grants WHERE attempt>1
    UNION ALL
    SELECT b.run,count(*)-1,0,count(*)-1,0 FROM plans b JOIN review_events r ON r.run_id=b.run
    WHERE json_extract(r.state,'$.stage')='Launching' GROUP BY b.run,r.schedule_sequence
    UNION ALL
    SELECT g.run,0,0,0,1 FROM grants g JOIN schedule_extensions x ON x.run_id=g.run
    JOIN json_each(x.state) a ON json_extract(a.value,'$.id')=g.task
    WHERE g.attempt=1 AND json_type(a.value,'$.objective')='text'
    UNION ALL
    SELECT b.run,1,0,0,0 FROM scope b JOIN clarifications c ON json_extract(c.state,'$.id')=b.run
    WHERE b.workflow='Clarification' AND json_extract(c.state,'$.answer_key') IS NOT NULL GROUP BY b.run
)
SELECT run,sum(interventions),sum(approvals),sum(retries),sum(fixes) FROM actions GROUP BY run
