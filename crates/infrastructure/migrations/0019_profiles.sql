-- Store custom definitions and selections only. Built-ins come from the
-- engine. Runs retain the exact selected definitions in their settings.
CREATE TABLE IF NOT EXISTS agent_profiles (
    project_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0),
    copies TEXT NOT NULL CHECK(json_type(copies)='array'),
    selected TEXT NOT NULL CHECK(json_type(selected)='object'),
    PRIMARY KEY(project_id, revision)
) STRICT;

PRAGMA user_version=19;
