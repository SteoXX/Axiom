-- Select metadata only. The view and admission use the same reservations.
SELECT a.run_id, json_quote(a.role), a.task, a.operation, a.plan_revision,
       json_quote(a.model), a.binding, a.reserved, a.retry, a.continuation,
       json_quote(a.observed_route),
       CASE WHEN unixepoch(a.ended_at)>=unixepoch(a.launched_at)
                 AND a.reserved THEN unixepoch(a.ended_at)-unixepoch(a.launched_at)
            END,
       CASE WHEN json_type(r.settings,'$.routing')='object' THEN a.point END,
       d.decision,a.prepared_bytes,a.prepared_measurement
FROM requests q JOIN runs r USING(request_id)
JOIN ai_reservations a ON a.run_id=r.run_id
LEFT JOIN route_decisions d ON d.run_id=a.run_id AND d.point=a.point AND d.operation IS a.operation
WHERE q.project_id=?1
ORDER BY a.run_id,a.recorded_at,a.role,a.ordinal
