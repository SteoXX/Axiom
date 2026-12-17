-- Keep one source of truth for registration and archive state.
CREATE VIEW projects AS
SELECT json_extract(p.value, '$.id') AS id,
       json_extract(p.value, '$.name') AS name,
       json_extract(p.value, '$.archived') AS archived,
       json_extract(p.value, '$.local_t3') AS local_t3,
       json_extract(p.value, '$.repositories') AS repositories
FROM (SELECT state FROM catalog ORDER BY revision DESC LIMIT 1) AS c,
     json_each(c.state, '$.projects') AS p;

CREATE TABLE preferences (
    revision INTEGER PRIMARY KEY,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    scope TEXT NOT NULL,
    owner TEXT NOT NULL,
    overrides TEXT NOT NULL
) STRICT;
CREATE INDEX preference_scope ON preferences(scope, owner, revision);

-- Retain historical owners even when their catalog registration is removed.
-- Null owner identifies work with no proven local project association.
-- request_id is the index key. A conflicting pre-v7 intent gets a
-- run-qualified key. The public RequestId always comes from intent.
CREATE TABLE requests (
    request_id TEXT PRIMARY KEY,
    project_id TEXT,
    intent TEXT NOT NULL
) STRICT;
CREATE INDEX request_project ON requests(project_id);
CREATE TABLE runs (
    run_id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL REFERENCES requests(request_id),
    created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    settings TEXT
) STRICT;
CREATE INDEX request_runs ON runs(request_id);
CREATE TABLE progress (
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    revision INTEGER NOT NULL,
    status TEXT NOT NULL,
    PRIMARY KEY (run_id, revision)
) STRICT;
CREATE TABLE evidence (
    run_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    summary TEXT NOT NULL,
    PRIMARY KEY (run_id, revision),
    FOREIGN KEY (run_id, revision) REFERENCES progress(run_id, revision)
) STRICT;
CREATE TABLE history_filters (
    project_id TEXT PRIMARY KEY,
    selection TEXT NOT NULL
) STRICT;
PRAGMA user_version = 7;
