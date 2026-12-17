CREATE TABLE IF NOT EXISTS publication_events (
    id INTEGER PRIMARY KEY,
    run_id TEXT NOT NULL,
    repository TEXT NOT NULL,
    schedule_sequence INTEGER NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0),
    operation TEXT NOT NULL,
    command_id TEXT NOT NULL UNIQUE,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    format_version INTEGER NOT NULL DEFAULT 1 CHECK(format_version=1),
    state TEXT NOT NULL CHECK(json_extract(state,'$.destination.run') IS run_id
        AND json_extract(state,'$.destination.repository') IS repository
        AND json_extract(state,'$.operation') IS operation
        AND json_extract(state,'$.sequence') IS schedule_sequence
        AND json_extract(state,'$.revision') IS revision),
    UNIQUE(run_id,repository,revision),
    FOREIGN KEY(run_id, schedule_sequence) REFERENCES schedules(run_id,sequence)
) STRICT;

CREATE VIEW IF NOT EXISTS current_publications AS
SELECT * FROM publication_events p
WHERE revision=(SELECT max(revision) FROM publication_events WHERE run_id=p.run_id AND repository=p.repository);

CREATE VIEW IF NOT EXISTS active_publications AS
SELECT s.project_id,p.run_id,p.repository FROM current_publications p
JOIN current_schedules s USING(run_id)
WHERE json_type(p.state,'$.state.Pending')='text';

PRAGMA user_version=16;
