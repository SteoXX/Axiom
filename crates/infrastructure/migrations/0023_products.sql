-- Product decisions precede repository registration and survive catalog removal.
CREATE TABLE IF NOT EXISTS products (
    project_id TEXT NOT NULL,
    sequence INTEGER NOT NULL CHECK(sequence > 0),
    recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    state TEXT NOT NULL,
    PRIMARY KEY (project_id, sequence)
) STRICT;
CREATE INDEX IF NOT EXISTS product_checkpoint_run ON products(json_extract(state,'$.build.pending.run'));
PRAGMA user_version=23;
