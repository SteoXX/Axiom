-- Optional operator observation. A missing duration is distinct from zero.
CREATE TABLE IF NOT EXISTS active_time (
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    revision INTEGER NOT NULL CHECK(revision > 0),
    seconds INTEGER CHECK(seconds IS NULL OR seconds >= 0),
    method TEXT CHECK(method IN ('Measured', 'Estimated')),
    CHECK((method IS NULL) = (seconds IS NULL)),
    PRIMARY KEY(run_id, revision)
) STRICT;

PRAGMA user_version=21;
