-- Recovery diagnostics refer to existing intent identities. They never grant
-- permission to start, retry, acknowledge or release an operation.
CREATE TABLE IF NOT EXISTS recovery_notices (
    target TEXT PRIMARY KEY,
    project_id TEXT,
    state TEXT NOT NULL
) STRICT;
PRAGMA user_version=18;
