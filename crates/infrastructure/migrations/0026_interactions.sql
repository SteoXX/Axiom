-- Accepted run inputs, never prompts, free text, test payloads or credentials.
-- An operator command may authorize several phases. Its ID is counted once.
CREATE TABLE IF NOT EXISTS run_inputs (
    command_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    origin TEXT NOT NULL CHECK(origin IN ('Operator','Test','Engine')),
    action TEXT NOT NULL,
    review_retry INTEGER NOT NULL DEFAULT 0 CHECK(review_retry IN (0,1)),
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT;
CREATE INDEX IF NOT EXISTS inputs_by_run ON run_inputs(run_id);
PRAGMA user_version=26;
