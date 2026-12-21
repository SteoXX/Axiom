-- One non-renewable grant bound to the first, immutable planning intent.
CREATE TABLE IF NOT EXISTS feature_automation (
    run_id TEXT PRIMARY KEY REFERENCES runs(run_id),
    command_id TEXT UNIQUE NOT NULL,
    enqueue_id TEXT UNIQUE,
    review_authorized INTEGER NOT NULL DEFAULT 0 CHECK(review_authorized IN (0,1)),
    state TEXT NOT NULL CHECK(state IN
        ('Planning','Executing','Reviewing','Stopped','Complete','Revoked'))
) STRICT;
PRAGMA user_version=25;
