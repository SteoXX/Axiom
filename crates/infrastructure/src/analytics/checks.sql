-- Final snapshots hold the accumulated receipts. Reading every snapshot
-- would count a single check again on each subsequent state change.
WITH scope AS (
    SELECT substr(r.run_id,-36) AS run, json_extract(q.intent,'$.workflow') AS workflow,
           (SELECT max(revision) FROM progress WHERE run_id=r.run_id) AS revision
    FROM requests q JOIN runs r USING(request_id) WHERE q.project_id=?1
), writers(run,state) AS (
    SELECT b.run,f.state FROM scope b JOIN features f ON f.revision=b.revision
    WHERE b.workflow='Implementation' AND json_extract(f.state,'$.id')=b.run
    UNION ALL
    SELECT b.run,w.state FROM scope b JOIN schedules s ON s.run_id=b.run
    JOIN worker_steps w ON w.operation=s.operation AND w.revision=(
        SELECT max(revision) FROM worker_steps WHERE operation=s.operation
    ) WHERE b.workflow='Planning'
), checks(run,passed) AS (
    SELECT run,json_extract(state,'$.implementation.stage')='Passed'
          AND json_extract(state,'$.implementation.evidence.exit')=0
          AND json_extract(state,'$.implementation.evidence.checkout_changed')=0
    FROM writers WHERE json_type(state,'$.implementation.evidence.exit')='integer'
    UNION ALL
    SELECT b.run,json_extract(e.value,'$.exit')=0 AND json_extract(e.value,'$.checkout_changed')=0
    FROM scope b JOIN schedules s ON s.run_id=b.run
    JOIN current_integrations i ON i.operation=s.operation
    JOIN json_each(i.state,'$.suite.evidence') e
    WHERE b.workflow='Planning' AND json_type(e.value,'$.exit')='integer'
)
SELECT run,sum(passed),sum(NOT passed) FROM checks GROUP BY run
