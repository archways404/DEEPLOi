CREATE TABLE project_backup_schedules (
    project_id TEXT PRIMARY KEY REFERENCES project_groups(id) ON DELETE CASCADE,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    hour_utc INTEGER NOT NULL CHECK (hour_utc BETWEEN 0 AND 23),
    retain INTEGER NOT NULL CHECK (retain BETWEEN 2 AND 30),
    next_at INTEGER NOT NULL,
    missed_at INTEGER
);

CREATE TABLE project_backup_runs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES project_groups(id) ON DELETE CASCADE,
    destination TEXT NOT NULL,
    phase TEXT NOT NULL CHECK (phase IN ('queued', 'snapshot', 'upload', 'ready', 'failed', 'pruned')),
    created_at INTEGER NOT NULL,
    try_at INTEGER NOT NULL DEFAULT 0,
    finished_at INTEGER,
    error TEXT
);

CREATE UNIQUE INDEX project_backup_run_active ON project_backup_runs(project_id)
    WHERE phase IN ('queued', 'snapshot', 'upload');
CREATE INDEX project_backup_run_history ON project_backup_runs(project_id, created_at DESC, id DESC);
