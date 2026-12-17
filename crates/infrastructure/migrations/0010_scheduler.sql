-- A grant and all of its slots become visible in the same journal append.
-- Keep earlier operation keys unique even across retries and closed runs.
CREATE TABLE IF NOT EXISTS schedules (
    id INTEGER PRIMARY KEY,
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    plan_sequence INTEGER NOT NULL,
    sequence INTEGER NOT NULL CHECK(sequence > 0),
    command_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    operation TEXT UNIQUE,
    related_operation TEXT REFERENCES schedules(operation),
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    state TEXT NOT NULL CHECK(json_valid(state)),
    status TEXT NOT NULL,
    UNIQUE (run_id, sequence),
    FOREIGN KEY (run_id, plan_sequence) REFERENCES planning(run_id, sequence)
) STRICT;
CREATE INDEX IF NOT EXISTS schedule_project ON schedules(project_id, id) WHERE operation IS NOT NULL;

CREATE VIEW IF NOT EXISTS current_schedules AS
SELECT * FROM schedules s
WHERE sequence = (SELECT max(sequence) FROM schedules WHERE run_id = s.run_id);

-- Only active task states occupy slots. Unknown outcomes and cancellation
-- requests are fields of the same lease and cannot free it accidentally.
CREATE VIEW IF NOT EXISTS active_leases AS
SELECT s.run_id, s.project_id,
       json_extract(t.value, '$.state.Active.operation') AS operation,
       json_extract(t.value, '$.state.Active.slots') AS slots,
       json_extract(t.value, '$.state.Active.provider_capacity') AS provider_capacity,
       json_extract(t.value, '$.state.Active.cancel_requested') AS cancel_requested
FROM current_schedules s, json_each(s.state, '$.tasks') t
WHERE json_type(t.value, '$.state.Active') = 'object';

CREATE TABLE IF NOT EXISTS worker_steps (
    operation TEXT NOT NULL,
    revision INTEGER NOT NULL,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    state TEXT NOT NULL,
    PRIMARY KEY (operation, revision)
) STRICT;
-- Only confidence changes are recorded. An uncertain standalone turn still
-- consumes its original slot, including when a later cancel is requested.
CREATE TABLE IF NOT EXISTS turn_observations (
    id INTEGER PRIMARY KEY,
    run_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    confirmed INTEGER NOT NULL CHECK(confirmed IN (0, 1)),
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (run_id, revision) REFERENCES progress(run_id, revision)
) STRICT;
CREATE INDEX IF NOT EXISTS observed_turn ON turn_observations(run_id, id);
PRAGMA user_version = 10;
