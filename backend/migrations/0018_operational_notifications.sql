CREATE TABLE notification_target (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    fingerprint TEXT NOT NULL
);

CREATE TABLE notification_deliveries (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))),
    target TEXT NOT NULL,
    event TEXT NOT NULL,
    subject TEXT NOT NULL,
    scope TEXT,
    path TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','delivered','failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    next_at INTEGER NOT NULL DEFAULT 0,
    finished_at INTEGER,
    last_error TEXT
);
CREATE INDEX notification_pending ON notification_deliveries(target,next_at,sequence)
    WHERE status='pending';

CREATE TRIGGER notify_docker_release
AFTER UPDATE OF status ON releases
WHEN NEW.status != OLD.status AND (
    NEW.status IN ('active','failed') OR
    (NEW.status='ready' AND EXISTS (SELECT 1 FROM environments WHERE id=NEW.environment_id AND approval_required=1))
)
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path)
    SELECT t.fingerprint,'deployment.docker.'||NEW.status,p.name,e.name,'/projects/'||p.id||'/releases/'||NEW.id
    FROM notification_target t JOIN projects p ON p.id=NEW.project_id JOIN environments e ON e.id=NEW.environment_id;
END;

CREATE TRIGGER notify_docker_promotion_failure
AFTER UPDATE OF status ON jobs
WHEN NEW.status='failed' AND OLD.status!='failed' AND NEW.job_type='release.promote'
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path)
    SELECT t.fingerprint,'deployment.docker.promotion_failed',p.name,e.name,'/projects/'||p.id||'/releases/'||r.id
    FROM notification_target t JOIN releases r ON r.id=json_extract(NEW.payload_json,'$.release_id')
    JOIN projects p ON p.id=r.project_id JOIN environments e ON e.id=r.environment_id;
END;

CREATE TRIGGER notify_kubernetes_apply
AFTER UPDATE OF status ON jobs
WHEN NEW.status IN ('succeeded','failed') AND NEW.status!=OLD.status AND NEW.job_type='cluster.application.apply'
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path)
    SELECT t.fingerprint,'deployment.kubernetes.'||NEW.status,a.application,a.namespace,'/clusters?focus='||a.cluster_id
    FROM notification_target t JOIN kubernetes_applications a ON a.job_id=NEW.id;
END;

CREATE TRIGGER notify_scheduled_backup
AFTER UPDATE OF phase,error ON project_backup_runs
WHEN (NEW.phase!=OLD.phase AND (NEW.phase='ready' OR (NEW.phase='failed' AND NEW.error IS NOT NULL)))
   OR (NEW.phase='upload' AND NEW.error IS NOT NULL AND OLD.error IS NULL)
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,path)
    SELECT t.fingerprint,'backup.offhost.'||CASE WHEN NEW.phase='upload' THEN 'retrying' ELSE NEW.phase END,
           p.name,'/projects/groups/'||p.id
    FROM notification_target t JOIN project_groups p ON p.id=NEW.project_id;
END;

CREATE TRIGGER notify_missed_backup
AFTER UPDATE OF missed_at ON project_backup_schedules
WHEN NEW.missed_at IS NOT NULL AND NEW.missed_at IS NOT OLD.missed_at
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,path)
    SELECT t.fingerprint,'backup.offhost.missed',p.name,'/projects/groups/'||p.id
    FROM notification_target t JOIN project_groups p ON p.id=NEW.project_id;
END;

CREATE TRIGGER notify_database_snapshot_insert
AFTER INSERT ON settings
WHEN NEW.key='last_database_snapshot'
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,path)
    SELECT fingerprint,'backup.database.ready','DEPLj database','/settings' FROM notification_target;
END;

CREATE TRIGGER notify_database_snapshot_update
AFTER UPDATE OF value_json ON settings
WHEN NEW.key='last_database_snapshot' AND NEW.value_json!=OLD.value_json
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,path)
    SELECT fingerprint,'backup.database.ready','DEPLj database','/settings' FROM notification_target;
END;
