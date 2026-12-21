-- Absence means no recovery permission, including every earlier one-shot.
-- Expiry, revocation and live ownership remain with feature_automation.
CREATE TABLE IF NOT EXISTS verification_grants (
    run_id TEXT PRIMARY KEY REFERENCES feature_automation(run_id),
    failed_operation TEXT UNIQUE REFERENCES schedules(operation)
) STRICT;
PRAGMA user_version=28;
