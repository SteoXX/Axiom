-- Changes in observation confidence stay attached to the original turn.
-- Record a fresh confirmation after cancellation to fence a delayed read.
CREATE TABLE IF NOT EXISTS turn_observations (
    id INTEGER PRIMARY KEY,
    run_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    confirmed INTEGER NOT NULL CHECK(confirmed IN (0, 1)),
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (run_id, revision) REFERENCES progress(run_id, revision)
) STRICT;
CREATE INDEX IF NOT EXISTS observed_turn ON turn_observations(run_id, id);
PRAGMA user_version = 11;
