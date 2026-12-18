-- Count each intent once. Repeated observations, recovery and local commands
-- do not issue new turns. A binding is evidence of a turn, not its bill.
WITH scope AS (
    SELECT substr(r.run_id,-36) AS run, json_extract(q.intent,'$.workflow') AS workflow
    FROM requests q JOIN runs r USING(request_id) WHERE q.project_id=?1
), plans AS (
    SELECT run FROM scope WHERE workflow='Planning'
), selections AS (
    SELECT d.run_id,d.operation,json_extract(d.point,'$.Planning') AS revision,
           json_extract(d.decision,'$.chosen') AS model,
           json_extract(a.value,'$.candidate.cost_micros.value') AS estimate
    FROM plans p JOIN route_decisions d ON d.run_id=p.run
    JOIN json_each(d.decision,'$.alternatives') a
      ON json_extract(a.value,'$.model')=json_extract(d.decision,'$.chosen')
), starts(run,model,reservations,turns,estimate) AS (
    SELECT p.run_id,json_extract(p.state,'$.model'),1,
           EXISTS(SELECT 1 FROM planning n WHERE n.run_id=p.run_id
                AND n.sequence>p.sequence
                AND json_extract(n.state,'$.revision')=json_extract(p.state,'$.revision')
                AND json_extract(n.state,'$.binding.turn') IS NOT NULL),
           d.estimate
    FROM plans b JOIN planning p ON p.run_id=b.run
    LEFT JOIN selections d ON d.run_id=p.run_id AND d.revision=json_extract(p.state,'$.revision')
    WHERE json_extract(p.state,'$.state')='Launching'

    UNION ALL
    SELECT s.run_id,coalesce(d.model,json_extract(w.state,'$.profile')),1,
           json_extract(w.state,'$.binding.turn') IS NOT NULL,d.estimate
    FROM plans b JOIN schedules s ON s.run_id=b.run
    LEFT JOIN selections d ON d.operation=s.operation
    LEFT JOIN worker_steps w ON w.operation=s.operation AND w.revision=(
        SELECT max(revision) FROM worker_steps WHERE operation=s.operation
    )
    WHERE s.kind='Grant' AND (d.operation IS NOT NULL OR w.operation IS NOT NULL)

    UNION ALL
    SELECT r.run_id,coalesce(d.model,json_extract(r.state,'$.requested_route')),1,
           EXISTS(SELECT 1 FROM review_events n WHERE n.run_id=r.run_id
                AND n.operation=r.operation AND json_extract(n.state,'$.binding.turn') IS NOT NULL),
           d.estimate
    FROM plans b JOIN review_events r ON r.run_id=b.run
    LEFT JOIN selections d ON d.operation=r.operation
    WHERE json_extract(r.state,'$.stage')='Launching'

    UNION ALL
    SELECT b.run,json_extract(f.state,'$.profile'),
           max(json_extract(f.state,'$.phase')='Launching'),
           max(json_extract(f.state,'$.binding.turn') IS NOT NULL),NULL
    FROM scope b JOIN features f ON json_extract(f.state,'$.id')=b.run
    WHERE b.workflow='Implementation'
    GROUP BY b.run,json_extract(f.state,'$.profile')
    HAVING max(json_extract(f.state,'$.phase')='Launching'
               OR json_extract(f.state,'$.binding.turn') IS NOT NULL)

    UNION ALL
    SELECT b.run,json_extract(c.state,'$.profile'),
           max(json_extract(c.state,'$.phase')='Launching')+max(json_extract(c.state,'$.phase')='Sending'),
           max(json_extract(c.state,'$.first') IS NOT NULL)+max(json_extract(c.state,'$.second') IS NOT NULL),NULL
    FROM scope b JOIN clarifications c ON json_extract(c.state,'$.id')=b.run
    WHERE b.workflow='Clarification'
    GROUP BY b.run,json_extract(c.state,'$.profile')
)
SELECT run,json_quote(model),reservations,turns,estimate FROM starts
ORDER BY run,model
