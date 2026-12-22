-- One row per original AI reservation. This view writes no ledger and can
-- resolve an original binding even after the initial acknowledgement was lost.
-- An earlier development build used a v30 view without preparation evidence.
-- It owns no data. Recreate only this projection in the upgrade transaction.
DROP VIEW IF EXISTS ai_reservations;
CREATE VIEW ai_reservations AS
WITH planning_owners AS (
    -- Before v7 a planning UUID could also name a local clarification or
    -- standalone implementation. Only its workflow owns this projection.
    SELECT j.run_id AS storage_key, substr(j.run_id,-36) AS plan_run
    FROM requests q JOIN runs j USING(request_id)
    WHERE json_extract(q.intent,'$.workflow')='Planning'
), writers AS (
    SELECT s.run_id, s.operation, s.sequence, s.recorded_at,
           json_type(p.state,'$.workspace.plan.repair')='text' AS fixed_repair,
           json_extract(t.value,'$.id') AS task,
           json_extract(t.value,'$.attempts') > 1 AS retry,
           EXISTS (
               SELECT 1 FROM schedule_extensions x, json_each(x.state) a
               WHERE x.run_id=s.run_id AND x.sequence<=s.sequence
                 AND json_extract(a.value,'$.id')=json_extract(t.value,'$.id')
                 AND json_type(a.value,'$.objective')='text'
           ) AS fix,
           EXISTS (
               SELECT 1 FROM json_each(p.state,'$.workspace.plan.tasks') a
               JOIN json_each(a.value,'$.scopes') w
               WHERE json_extract(a.value,'$.id')=json_extract(t.value,'$.id')
                 AND json_array_length(w.value,'$.write')>0
           ) AS original_writer
    FROM schedules s
    JOIN planning p ON p.run_id=s.run_id AND p.sequence=s.plan_sequence
    JOIN json_each(s.state,'$.tasks') t ON json_extract(t.value,'$.operation')=s.operation
    WHERE s.kind='Grant'
), direct_features AS (
    SELECT j.run_id, f.state, f.revision, f.recorded_at,
           json_extract(f.state,'$.profile') AS model
    FROM requests q JOIN runs j USING(request_id)
    JOIN features f ON CASE WHEN json_valid(f.state) THEN json_extract(f.state,'$.id') END=substr(j.run_id,-36)
    WHERE json_extract(q.intent,'$.workflow')='Implementation'
), clarifications_by_run AS (
    SELECT j.run_id, c.state, c.revision, c.recorded_at,
           json_extract(c.state,'$.profile') AS model
    FROM requests q JOIN runs j USING(request_id)
    JOIN clarifications c ON CASE WHEN json_valid(c.state) THEN json_extract(c.state,'$.id') END=substr(j.run_id,-36)
    WHERE json_extract(q.intent,'$.workflow')='Clarification'
)
SELECT owner.storage_key AS run_id, 'Planning' AS role, NULL AS task, NULL AS operation,
       p.recorded_at, p.sequence AS ordinal,
       json_extract(p.state,'$.revision') AS plan_revision,
       json_extract(p.state,'$.model') AS model,
       json_object('Planning',json_extract(p.state,'$.revision')) AS point,
       (SELECT json_extract(n.state,'$.binding') FROM planning n
        WHERE n.run_id=p.run_id AND n.sequence>p.sequence
          AND json_extract(n.state,'$.revision')=json_extract(p.state,'$.revision')
          AND json_type(n.state,'$.binding')='object'
        ORDER BY n.sequence DESC LIMIT 1) AS binding,
       1 AS reserved, NULL AS retry, 0 AS continuation, NULL AS observed_route,
       (SELECT min(n.recorded_at) FROM planning n
        WHERE n.run_id=p.run_id AND n.sequence>p.sequence
          AND json_extract(n.state,'$.revision')=json_extract(p.state,'$.revision')
          AND json_type(n.state,'$.binding')='object'
          AND coalesce(json_extract(n.state,'$.state') NOT IN ('Launching','Running','NativePending'),0)
        ) AS ended_at, json_extract(p.state,'$.prepared_prompt_bytes') AS prepared_bytes,
       p.recorded_at AS launched_at, NULL AS prepared_measurement
FROM planning p JOIN planning_owners owner ON owner.plan_run=p.run_id
WHERE json_extract(p.state,'$.state')='Launching'

UNION ALL
SELECT owner.storage_key, CASE WHEN w.fix OR w.fixed_repair THEN 'Repair' ELSE 'Worker' END, w.task, w.operation,
       w.recorded_at, w.sequence, NULL, json_extract(n.state,'$.profile'),
       json_object('Worker',json_object('operation',w.operation,'task',w.task,
                   'fix',json(CASE w.fix WHEN 1 THEN 'true' ELSE 'false' END))),
       json_extract(n.state,'$.binding'), 1, w.retry, 0, NULL,
       (SELECT min(ended.recorded_at) FROM worker_steps ended WHERE ended.operation=w.operation
        AND json_extract(ended.state,'$.binding.status') IN ('Completed','Failed','Interrupted')),
       json_extract(n.state,'$.prompt_bytes'),
       (SELECT min(launch.recorded_at) FROM worker_steps launch WHERE launch.operation=w.operation
        AND json_extract(launch.state,'$.phase')='Launching'), NULL
FROM writers w JOIN planning_owners owner ON owner.plan_run=w.run_id
LEFT JOIN worker_steps n ON n.operation=w.operation AND n.revision=(
    SELECT max(revision) FROM worker_steps WHERE operation=w.operation
)
WHERE w.fix OR w.original_writer

UNION ALL
SELECT owner.storage_key, 'Review', NULL, r.operation, r.recorded_at, r.revision, NULL,
       json_extract(r.state,'$.requested_route'),
       json_object('Review',r.operation),
       (SELECT json_extract(n.state,'$.binding') FROM review_events n
        WHERE n.run_id=r.run_id AND n.operation=r.operation
          AND json_type(n.state,'$.binding')='object'
        ORDER BY n.revision DESC LIMIT 1),
       1, EXISTS(SELECT 1 FROM review_events prior
                 WHERE prior.run_id=r.run_id AND prior.schedule_sequence=r.schedule_sequence
                   AND prior.revision<r.revision AND json_extract(prior.state,'$.stage')='Launching'),
       0, (SELECT json_extract(n.state,'$.observed_route') FROM review_events n
           WHERE n.run_id=r.run_id AND n.operation=r.operation
             AND json_type(n.state,'$.observed_route')='text'
           ORDER BY n.revision DESC LIMIT 1),
       (SELECT min(n.recorded_at) FROM review_events n
        WHERE n.run_id=r.run_id AND n.operation=r.operation
          AND json_type(n.state,'$.binding')='object'
          AND json_extract(n.state,'$.stage') IN ('Reviewed','Failed','Stale','Exhausted')),
       json_extract(r.state,'$.job.context.input_bytes'), r.recorded_at, NULL
FROM review_events r JOIN planning_owners owner ON owner.plan_run=r.run_id
WHERE json_extract(r.state,'$.stage')='Launching'

UNION ALL
SELECT f.run_id, 'Worker', NULL, NULL, f.recorded_at, f.revision, NULL, f.model,
       NULL,
       (SELECT json_extract(n.state,'$.binding')
        FROM direct_features n WHERE n.run_id=f.run_id AND json_type(n.state,'$.binding')='object'
        ORDER BY n.revision DESC LIMIT 1),
       json_extract(f.state,'$.phase')='Launching', NULL, 0, NULL,
       (SELECT min(n.recorded_at) FROM direct_features n WHERE n.run_id=f.run_id
        AND json_extract(n.state,'$.binding.status') IN ('Completed','Failed','Interrupted')),
       json_extract(f.state,'$.prompt_bytes'), f.recorded_at, NULL
FROM direct_features f WHERE f.revision=(
    SELECT n.revision FROM direct_features n
    WHERE n.run_id=f.run_id AND (json_extract(n.state,'$.phase')='Launching'
          OR json_type(n.state,'$.binding')='object')
    ORDER BY n.revision LIMIT 1
)

UNION ALL
SELECT c.run_id, 'Clarification', NULL, NULL, c.recorded_at, c.revision, NULL, c.model,
       NULL,
       (SELECT json_object('thread',json_extract(n.state,'$.thread'),'turn',json_extract(n.state,'$.first'),
                           'measurement',json_extract(n.state,'$.first_measurement'))
        FROM clarifications_by_run n
        WHERE n.run_id=c.run_id AND json_type(n.state,'$.first')='text'
        ORDER BY n.revision DESC LIMIT 1),
       json_extract(c.state,'$.phase')='Launching', NULL, 0, NULL,
       (SELECT min(n.recorded_at) FROM clarifications_by_run n
        WHERE n.run_id=c.run_id AND json_type(n.state,'$.first')='text'
          AND json_extract(n.state,'$.phase') IN ('Waiting','Interrupted','Failed','InvalidReply')),
       json_extract(c.state,'$.first_measurement.prompt_bytes'), c.recorded_at, json_extract(c.state,'$.first_measurement')
FROM clarifications_by_run c WHERE c.revision=(
    SELECT n.revision FROM clarifications_by_run n
    WHERE n.run_id=c.run_id AND (json_extract(n.state,'$.phase')='Launching'
          OR json_type(n.state,'$.first')='text')
    ORDER BY n.revision LIMIT 1
)

UNION ALL
SELECT c.run_id, 'Clarification', NULL, NULL, c.recorded_at, c.revision, NULL, c.model,
       NULL,
       (SELECT json_object('thread',json_extract(n.state,'$.thread'),'turn',json_extract(n.state,'$.second'),
                           'measurement',json_extract(n.state,'$.second_measurement'))
        FROM clarifications_by_run n
        WHERE n.run_id=c.run_id AND json_type(n.state,'$.second')='text'
        ORDER BY n.revision DESC LIMIT 1),
       json_extract(c.state,'$.phase')='Sending', NULL, 1, NULL,
       (SELECT min(n.recorded_at) FROM clarifications_by_run n
        WHERE n.run_id=c.run_id AND json_type(n.state,'$.second')='text'
          AND json_extract(n.state,'$.phase') IN ('Completed','Interrupted','Failed','InvalidReply')),
       json_extract(c.state,'$.second_measurement.prompt_bytes'), c.recorded_at, json_extract(c.state,'$.second_measurement')
FROM clarifications_by_run c WHERE c.revision=(
    SELECT n.revision FROM clarifications_by_run n
    WHERE n.run_id=c.run_id AND (json_extract(n.state,'$.phase')='Sending'
          OR json_type(n.state,'$.second')='text')
    ORDER BY n.revision LIMIT 1
);

PRAGMA user_version=31;
