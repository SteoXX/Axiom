CREATE TABLE IF NOT EXISTS schedule_extensions (
    run_id TEXT NOT NULL, sequence INTEGER NOT NULL,
    state TEXT NOT NULL CHECK(json_valid(state)),
    PRIMARY KEY(run_id,sequence),
    FOREIGN KEY(run_id,sequence) REFERENCES schedules(run_id,sequence)
) STRICT;

CREATE TABLE IF NOT EXISTS review_events (
    id INTEGER PRIMARY KEY,
    run_id TEXT NOT NULL,
    schedule_sequence INTEGER NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0),
    operation TEXT NOT NULL,
    command_id TEXT NOT NULL UNIQUE,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    format_version INTEGER NOT NULL DEFAULT 1 CHECK(format_version=1),
    state TEXT NOT NULL CHECK(json_extract(state,'$.job.id') IS operation
        AND json_extract(state,'$.job.packet.candidate.run') IS run_id
        AND json_extract(state,'$.job.packet.candidate.sequence') IS schedule_sequence
        AND json_extract(state,'$.revision') IS revision),
    UNIQUE(run_id, revision),
    FOREIGN KEY(run_id, schedule_sequence) REFERENCES schedules(run_id,sequence)
) STRICT;
CREATE VIEW IF NOT EXISTS current_reviews AS
SELECT * FROM review_events r
WHERE revision=(SELECT max(revision) FROM review_events WHERE run_id=r.run_id);
CREATE VIEW IF NOT EXISTS active_reviews AS
SELECT r.run_id,s.project_id,1 AS slots,
       json_extract(r.state,'$.capacity') AS provider_capacity
FROM current_reviews r JOIN current_schedules s USING(run_id)
WHERE json_extract(r.state,'$.stage') IN ('Launching','Running');

PRAGMA user_version=15;
