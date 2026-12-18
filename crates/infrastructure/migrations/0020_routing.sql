-- Project rules and per-effect selections have independent, append-only lives.
-- Pre-routing runs intentionally have no inferred decision or measurements.
CREATE TABLE IF NOT EXISTS routing_policies (
    project_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0),
    policy TEXT NOT NULL CHECK(json_extract(policy, '$.revision') IS revision),
    PRIMARY KEY(project_id, revision)
) STRICT;

CREATE TABLE IF NOT EXISTS route_decisions (
    id INTEGER PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    point TEXT NOT NULL CHECK(json_valid(point)),
    operation TEXT UNIQUE,
    decision TEXT NOT NULL CHECK(json_type(decision, '$.chosen') IS 'text'),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%d %H:%M:%f','now')),
    UNIQUE(run_id, point)
) STRICT;

PRAGMA user_version=20;
