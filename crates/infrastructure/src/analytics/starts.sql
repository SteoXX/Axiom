-- Count each intent once. Repeated observations, recovery and local commands
-- do not issue new turns. A binding is evidence of a turn, not its bill.
WITH scope AS (
    SELECT substr(r.run_id,-36) AS run, json_extract(q.intent,'$.workflow') AS workflow,
           json_type(r.settings,'$.routing')='object' AS routed
    FROM requests q JOIN runs r USING(request_id) WHERE q.project_id=?1
), plans AS (
    SELECT run FROM scope WHERE workflow='Planning'
), grants AS (
    SELECT s.run_id,s.operation,s.sequence,s.plan_sequence,json_extract(t.value,'$.id') AS task
    FROM plans b JOIN schedules s ON s.run_id=b.run
    JOIN json_each(s.state,'$.tasks') t ON json_extract(t.value,'$.operation')=s.operation
    WHERE s.kind='Grant'
), writers AS (
    -- Classify the original grant independently of route and launch receipts.
    -- Read-only checks never reserve a provider, even in a repair batch.
    SELECT g.*,0 AS fix FROM grants g
    JOIN planning p ON p.run_id=g.run_id AND p.sequence=g.plan_sequence
    WHERE EXISTS (
        SELECT 1 FROM json_each(p.state,'$.workspace.plan.tasks') t
        JOIN json_each(t.value,'$.scopes') w
        WHERE json_extract(t.value,'$.id')=g.task AND json_array_length(w.value,'$.write')>0
    )
    UNION ALL
    SELECT g.*,1 AS fix FROM grants g
    JOIN schedule_extensions x ON x.run_id=g.run_id AND x.sequence<=g.sequence
    JOIN json_each(x.state) a ON json_extract(a.value,'$.id')=g.task
    WHERE json_type(a.value,'$.objective')='text'
), starts(run,model,reservations,turns,point,operation) AS (
    SELECT p.run_id,json_extract(p.state,'$.model'),1,
           EXISTS(SELECT 1 FROM planning n WHERE n.run_id=p.run_id
                AND n.sequence>p.sequence
                AND json_extract(n.state,'$.revision')=json_extract(p.state,'$.revision')
                AND json_extract(n.state,'$.binding.turn') IS NOT NULL),
           json_object('Planning',json_extract(p.state,'$.revision')),NULL
    FROM plans b JOIN planning p ON p.run_id=b.run
    WHERE json_extract(p.state,'$.state')='Launching'

    UNION ALL
    SELECT g.run_id,json_extract(w.state,'$.profile'),1,
           json_extract(w.state,'$.binding.turn') IS NOT NULL,
           json_object('Worker',json_object('operation',g.operation,'task',g.task,
                       'fix',json(CASE g.fix WHEN 1 THEN 'true' ELSE 'false' END))),g.operation
    FROM writers g
    LEFT JOIN worker_steps w ON w.operation=g.operation AND w.revision=(
        SELECT max(revision) FROM worker_steps WHERE operation=g.operation
    )

    UNION ALL
    SELECT r.run_id,json_extract(r.state,'$.requested_route'),1,
           EXISTS(SELECT 1 FROM review_events n WHERE n.run_id=r.run_id
                AND n.operation=r.operation AND json_extract(n.state,'$.binding.turn') IS NOT NULL),
           json_object('Review',r.operation),r.operation
    FROM plans b JOIN review_events r ON r.run_id=b.run
    WHERE json_extract(r.state,'$.stage')='Launching'

    UNION ALL
    SELECT b.run,json_extract(f.state,'$.profile'),
           max(json_extract(f.state,'$.phase')='Launching'),
           max(json_extract(f.state,'$.binding.turn') IS NOT NULL),NULL,NULL
    FROM scope b JOIN features f ON json_extract(f.state,'$.id')=b.run
    WHERE b.workflow='Implementation'
    GROUP BY b.run,json_extract(f.state,'$.profile')
    HAVING max(json_extract(f.state,'$.phase')='Launching'
               OR json_extract(f.state,'$.binding.turn') IS NOT NULL)

    UNION ALL
    SELECT b.run,json_extract(c.state,'$.profile'),
           max(json_extract(c.state,'$.phase')='Launching')+max(json_extract(c.state,'$.phase')='Sending'),
           max(json_extract(c.state,'$.first') IS NOT NULL)+max(json_extract(c.state,'$.second') IS NOT NULL),NULL,NULL
    FROM scope b JOIN clarifications c ON json_extract(c.state,'$.id')=b.run
    WHERE b.workflow='Clarification'
    GROUP BY b.run,json_extract(c.state,'$.profile')
)
-- Only match a decision for this exact revision or operation, including
-- task and repair identity. A missing row still leaves a reservation.
SELECT s.run,json_quote(s.model),s.reservations,s.turns,
       CASE WHEN b.routed THEN s.point END,d.decision
FROM starts s JOIN scope b ON b.run=s.run
LEFT JOIN route_decisions d ON d.run_id=s.run AND d.point=s.point AND d.operation IS s.operation
ORDER BY s.run,s.model
