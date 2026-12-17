-- Original evidence remains in the schedule and review journals. A decision
-- survives a restart and its answer cannot grant additional attempts.
CREATE TABLE IF NOT EXISTS budget_decisions (
    sequence INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    command_id TEXT NOT NULL,
    after_event INTEGER NOT NULL,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    format_version INTEGER NOT NULL DEFAULT 1 CHECK(format_version=1),
    state TEXT NOT NULL CHECK(json_extract(state, '$.id') IS id AND json_extract(state, '$.run') IS run_id)
) STRICT;
CREATE INDEX IF NOT EXISTS decision_run ON budget_decisions(run_id);
CREATE TABLE IF NOT EXISTS budget_answers (
    sequence INTEGER PRIMARY KEY,
    command_id TEXT NOT NULL UNIQUE,
    decision TEXT NOT NULL UNIQUE REFERENCES budget_decisions(id),
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    format_version INTEGER NOT NULL DEFAULT 1 CHECK(format_version=1),
    answer TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS repair_events (
    sequence INTEGER PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    operation TEXT NOT NULL UNIQUE,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    format_version INTEGER NOT NULL DEFAULT 1 CHECK(format_version=1),
    problems TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('grant','denied','resolved')),
    decision TEXT REFERENCES budget_decisions(id),
    -- The unresolved subset can change after the decision was first created.
    receipt TEXT,
    state TEXT NOT NULL,
    CHECK((kind='denied') = (decision IS NOT NULL)),
    CHECK((kind='denied') = (receipt IS NOT NULL)),
    CHECK(json_extract(receipt,'$.id') IS decision)
) STRICT;
CREATE INDEX IF NOT EXISTS repair_run ON repair_events(run_id,sequence);
CREATE TABLE IF NOT EXISTS repair_verifications (
    review TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    schedule_sequence INTEGER NOT NULL,
    after_event INTEGER NOT NULL,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    format_version INTEGER NOT NULL DEFAULT 1 CHECK(format_version=1),
    vector TEXT NOT NULL CHECK(json_type(vector)='object' AND vector!='{}'),
    problems TEXT NOT NULL CHECK(json_array_length(problems)>0),
    FOREIGN KEY(run_id, schedule_sequence) REFERENCES schedules(run_id, sequence)
) STRICT;

-- Resolve only the matching problem streaks. Keep immutable historical
-- receipts for replay and preserve task stops and overall cycle stops.
CREATE VIEW IF NOT EXISTS active_budget_decisions AS
WITH active AS (
    SELECT d.sequence,d.id,d.run_id,d.state,
           (SELECT json_group_array(p.value) FROM json_each(d.state,'$.problems') p
            WHERE NOT EXISTS (
                SELECT 1 FROM repair_events e, json_each(e.problems) resolved
                WHERE e.run_id=d.run_id AND e.sequence>d.after_event
                  AND e.kind='resolved' AND resolved.value=p.value
            )) AS remaining
    FROM budget_decisions d
)
SELECT sequence,id,run_id,
    CASE WHEN json_extract(state,'$.limit')='RepairCycles' THEN state
         ELSE json_set(state,'$.problems',json(remaining)) END AS state
FROM active
WHERE json_extract(state,'$.task') IS NOT NULL
   OR json_extract(state,'$.limit')='RepairCycles' OR json_array_length(remaining)>0;
PRAGMA user_version=14;
