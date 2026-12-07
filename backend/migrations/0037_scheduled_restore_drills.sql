CREATE TABLE project_restore_drills (
    project_id TEXT PRIMARY KEY REFERENCES project_groups(id) ON DELETE CASCADE,
    interval_days INTEGER NOT NULL CHECK(interval_days BETWEEN 1 AND 90),
    next_at INTEGER NOT NULL,
    operation_id TEXT,
    backup_id TEXT,
    started_at INTEGER,
    verified_at INTEGER,
    error TEXT
);

CREATE TRIGGER notify_failed_restore_drill
AFTER UPDATE OF operation_id ON project_restore_drills
WHEN OLD.operation_id IS NOT NULL AND NEW.operation_id IS NULL AND NEW.error IS NOT NULL
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,path)
    SELECT t.fingerprint,'backup.restore_drill.failed',g.name,'/projects/groups/'||g.id||'#project-k3s-backups-title'
    FROM notification_target t JOIN project_groups g ON g.id=NEW.project_id;
END;
