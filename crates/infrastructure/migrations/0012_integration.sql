-- Only schedules admitted by the local graph adapter carry pins. Older
-- grants keep their original worker journal and cannot acquire pins later.
CREATE TABLE IF NOT EXISTS schedule_pins (
    run_id TEXT PRIMARY KEY,
    sequence INTEGER NOT NULL DEFAULT 1 CHECK(sequence = 1),
    state TEXT NOT NULL CHECK(json_type(state) = 'object'),
    FOREIGN KEY (run_id, sequence) REFERENCES schedules(run_id, sequence)
) STRICT;

-- Integration never adds another capacity claim. Its operation is the unique
-- scheduler grant. Each command intent and its receipt have separate rows.
CREATE TABLE IF NOT EXISTS integration_steps (
    operation TEXT NOT NULL REFERENCES schedules(operation),
    revision INTEGER NOT NULL CHECK(revision > 0),
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    state TEXT NOT NULL CHECK(json_extract(state, '$.operation') IS operation),
    PRIMARY KEY (operation, revision)
) STRICT;

CREATE VIEW IF NOT EXISTS current_integrations AS
SELECT * FROM integration_steps i
WHERE revision = (SELECT max(revision) FROM integration_steps WHERE operation = i.operation);

-- An intent on a pinned schedule requires the complete original input set.
-- Include missing records so that a worker cannot skip composition.
CREATE VIEW IF NOT EXISTS stale_integration_inputs AS
SELECT g.operation
FROM schedules g
JOIN schedule_pins p ON p.run_id = g.run_id
JOIN current_schedules s ON s.run_id = g.run_id
LEFT JOIN current_integrations i ON i.operation = g.operation
WHERE g.operation IS NOT NULL AND (
    i.operation IS NULL OR EXISTS (
        SELECT 1 FROM json_each(i.state, '$.inputs') input
        WHERE NOT EXISTS (
            SELECT 1 FROM json_each(s.state, '$.tasks') t
            WHERE json_extract(t.value, '$.id') = input.key
            AND json_extract(t.value, '$.operation') = input.value
            AND json_extract(t.value, '$.state') = 'Succeeded'
        )
    )
);
PRAGMA user_version = 12;
