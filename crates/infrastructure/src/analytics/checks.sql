-- Record the verdict when each receipt first appeared. Later invalidation
-- affects delivery readiness but cannot rewrite a completed check.
-- An absent receipt is still unknown. A terminal receipt with a null
-- exit code (timeout or signal) is a failure even if the checkout is clean.
WITH scope AS (
    SELECT r.run_id AS key, substr(r.run_id,-36) AS run, json_extract(q.intent,'$.workflow') AS workflow
    FROM requests q JOIN runs r USING(request_id) WHERE q.project_id=?1
), writers(run,operation,revision,state) AS (
    SELECT b.run,NULL,f.revision,f.state FROM scope b JOIN progress p ON p.run_id=b.key
    JOIN features f ON f.revision=p.revision
    WHERE b.workflow='Implementation' AND json_extract(f.state,'$.id')=b.run
    UNION ALL
    SELECT b.run,w.operation,w.revision,w.state FROM scope b JOIN schedules s ON s.run_id=b.run
    JOIN worker_steps w ON w.operation=s.operation WHERE b.workflow='Planning'
), receipts AS (
    SELECT run,row_number() OVER (PARTITION BY run,operation ORDER BY revision) AS ordinal,
           json_extract(state,'$.implementation.stage')='Passed'
           AND json_extract(state,'$.implementation.evidence.exit') IS 0
           AND json_extract(state,'$.implementation.evidence.checkout_changed')=0 AS passed
    FROM writers WHERE json_type(state,'$.implementation.evidence')='object'
), checks(run,passed) AS (
    SELECT run,passed FROM receipts WHERE ordinal=1
    UNION ALL
    -- A suite appends one receipt to settle a Checking intent. Only a
    -- successful intermediate or final transition accepts that receipt.
    SELECT b.run,coalesce(json_extract(n.state,'$.suite.verdicts[#-1]'),
                json_extract(n.state,'$.phase') IN ('Preparing','Passed'))
           AND json_extract(n.state,'$.suite.evidence[#-1].exit') IS 0
           AND json_extract(n.state,'$.suite.evidence[#-1].checkout_changed')=0
    FROM scope b JOIN schedules s ON s.run_id=b.run
    JOIN integration_steps i ON i.operation=s.operation
    JOIN integration_steps n ON n.operation=i.operation AND n.revision=i.revision+1
    WHERE b.workflow='Planning' AND json_extract(i.state,'$.phase')='Checking'
      AND json_array_length(n.state,'$.suite.evidence')=json_array_length(i.state,'$.suite.evidence')+1
      AND json_type(n.state,'$.suite.evidence[#-1]')='object'
)
SELECT run,sum(passed),sum(NOT passed) FROM checks GROUP BY run
