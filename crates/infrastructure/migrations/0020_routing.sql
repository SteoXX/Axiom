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


-- Only outcomes with a route-matched provider receipt qualify. The observed
-- interval includes queueing and local validation through the terminal event.
CREATE TABLE IF NOT EXISTS route_outcomes (
    operation TEXT PRIMARY KEY REFERENCES route_decisions(operation),
    project_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('worker','fix','review')),
    model TEXT NOT NULL,
    passed INTEGER NOT NULL CHECK(passed IN (0,1)),
    elapsed_ms INTEGER NOT NULL CHECK(elapsed_ms >= 0),
    observed_at INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE INDEX IF NOT EXISTS route_history ON route_outcomes(project_id, kind, model);
PRAGMA user_version=20;
