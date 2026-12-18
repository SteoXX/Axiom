-- Profile controls have an independent revision. A stale desktop cannot
-- resume after a newer pause, even if no schedule has changed meanwhile.
CREATE TABLE IF NOT EXISTS engine_control (
    id INTEGER PRIMARY KEY CHECK(id=1),
    revision INTEGER NOT NULL CHECK(revision>=0),
    paused INTEGER NOT NULL CHECK(paused IN (0,1))
) STRICT;
INSERT OR IGNORE INTO engine_control VALUES (1,0,0);

-- Claim each mutating IPC request once before dispatch. Store neither
-- prompts nor responses here. A missing reply requires a fresh snapshot.
CREATE TABLE IF NOT EXISTS engine_requests (
    request_id TEXT PRIMARY KEY
) STRICT;
PRAGMA user_version=17;
