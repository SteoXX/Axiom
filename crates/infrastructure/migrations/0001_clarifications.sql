CREATE TABLE IF NOT EXISTS clarifications (
    revision INTEGER PRIMARY KEY,
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    state TEXT NOT NULL
) STRICT;
PRAGMA user_version = 1;
