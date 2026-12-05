CREATE TABLE approval_flag_observations (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES project_groups(id) ON DELETE CASCADE,
    environment_id TEXT REFERENCES environments(id) ON DELETE SET NULL,
    integration_id TEXT NOT NULL,
    checkgate_environment_id TEXT NOT NULL,
    observed_at TEXT NOT NULL,
    flags_json TEXT NOT NULL
);
