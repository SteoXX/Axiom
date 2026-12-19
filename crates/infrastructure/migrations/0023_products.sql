-- Product decisions precede repository registration and survive catalog removal.
CREATE TABLE IF NOT EXISTS products (
    project_id TEXT NOT NULL,
    sequence INTEGER NOT NULL CHECK(sequence > 0),
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    state TEXT NOT NULL,
    PRIMARY KEY (project_id, sequence)
) STRICT;
PRAGMA user_version=23;
