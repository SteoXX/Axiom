-- An interrupted probe is never resumed implicitly. Capture the grant and
-- pinned input before cloning and each individual check before spawning.
CREATE TABLE IF NOT EXISTS functional_probes (
    operation TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    repository_id TEXT NOT NULL,
    base TEXT NOT NULL,
    probe TEXT NOT NULL,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT;
CREATE INDEX IF NOT EXISTS probes_by_project ON functional_probes(project_id);
CREATE TABLE IF NOT EXISTS functional_checks (
    operation TEXT NOT NULL REFERENCES functional_probes(operation),
    attempt INTEGER NOT NULL CHECK(attempt IN (1,2)),
    receipt TEXT,
    owner TEXT,
    checkout TEXT,
    output TEXT,
    -- No receipt can be synthesized for a launch failure or an abandoned check.
    closed INTEGER NOT NULL DEFAULT 0 CHECK(closed IN (0,1)),
    PRIMARY KEY (operation,attempt)
) STRICT;
CREATE INDEX IF NOT EXISTS pending_checks ON functional_checks(operation)
    WHERE receipt IS NULL AND closed=0;
CREATE TABLE IF NOT EXISTS functional_defects (
    defect_id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    repository_id TEXT NOT NULL,
    scenario TEXT NOT NULL COLLATE NOCASE,
    UNIQUE(project_id,repository_id,scenario)
) STRICT;
CREATE TABLE IF NOT EXISTS functional_results (
    operation TEXT PRIMARY KEY REFERENCES functional_probes(operation),
    outcome TEXT NOT NULL,
    report TEXT,
    defect_id TEXT REFERENCES functional_defects(defect_id)
) STRICT;
CREATE TABLE IF NOT EXISTS functional_repairs (
    defect_id TEXT PRIMARY KEY REFERENCES functional_defects(defect_id),
    operation TEXT NOT NULL UNIQUE REFERENCES functional_results(operation),
    run_id TEXT NOT NULL REFERENCES runs(run_id)
) STRICT;
PRAGMA user_version=22;
