-- Optional operator observation. A missing duration is distinct from zero.
CREATE TABLE IF NOT EXISTS active_time (
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    revision INTEGER NOT NULL CHECK(revision > 0),
    command_id TEXT NOT NULL UNIQUE,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    format_version INTEGER NOT NULL DEFAULT 1 CHECK(format_version=1),
    seconds INTEGER CHECK(seconds IS NULL OR seconds >= 0),
    method TEXT CHECK(method IN ('Measured', 'Estimated')),
    CHECK((method IS NULL) = (seconds IS NULL)),
    PRIMARY KEY(run_id, revision)
) STRICT;

-- The timeline and the report share the same latest workflow receipt.
-- Keep the full index key for joins and expose the original ID to callers.
CREATE VIEW IF NOT EXISTS run_durations AS
SELECT r.run_id, q.project_id, r.created, r.rowid AS ordinal,
       json_quote(json_extract(q.intent,'$.workflow')) AS workflow,
       CASE WHEN EXISTS(SELECT 1 FROM active_reviews WHERE run_id=r.run_id)
                  OR EXISTS(SELECT 1 FROM active_publications WHERE run_id=r.run_id)
            THEN json_quote('Active') ELSE coalesce(s.status,p.status) END AS status,
       unixepoch('now')-unixepoch(r.created) AS live_seconds,
       unixepoch(CASE json_extract(q.intent,'$.workflow')
           WHEN 'Planning' THEN (SELECT max(recorded_at) FROM (
               SELECT recorded_at FROM planning WHERE run_id=substr(r.run_id,-36) AND sequence=p.revision
               UNION ALL SELECT s.recorded_at
               UNION ALL SELECT recorded_at FROM current_reviews WHERE run_id=r.run_id
               UNION ALL SELECT recorded_at FROM current_publications WHERE run_id=r.run_id
               UNION ALL SELECT a.recorded_at FROM budget_answers a JOIN budget_decisions d ON d.id=a.decision WHERE d.run_id=r.run_id
           ))
           WHEN 'Implementation' THEN (SELECT recorded_at FROM features WHERE revision=p.revision AND json_extract(state,'$.id')=substr(r.run_id,-36))
           WHEN 'Clarification' THEN (SELECT recorded_at FROM clarifications WHERE revision=p.revision AND json_extract(state,'$.id')=substr(r.run_id,-36))
       END)-unixepoch(r.created) AS last_seconds
FROM runs r JOIN requests q USING(request_id) JOIN progress p USING(run_id)
LEFT JOIN current_schedules s USING(run_id)
WHERE p.revision=(SELECT max(revision) FROM progress WHERE run_id=r.run_id);

PRAGMA user_version=21;
