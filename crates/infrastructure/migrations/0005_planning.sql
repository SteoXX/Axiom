CREATE TABLE planning (
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    sequence INTEGER NOT NULL CHECK(sequence > 0),
    plan_id TEXT NOT NULL,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    state TEXT NOT NULL,
    PRIMARY KEY (run_id, sequence)
) STRICT;
CREATE INDEX planning_project ON planning (project_id, run_id, sequence);
PRAGMA user_version = 5;
