CREATE TABLE environment_smoke_checks (
    environment_id TEXT PRIMARY KEY REFERENCES environments(id) ON DELETE CASCADE,
    url TEXT NOT NULL
);

CREATE TABLE deployment_smoke_checks (
    rollout_job_id TEXT PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
    environment_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    release_id TEXT REFERENCES releases(id) ON DELETE CASCADE,
    check_job_id TEXT NOT NULL UNIQUE,
    url TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','passed','failed','skipped')),
    http_status INTEGER,
    detail TEXT,
    checked_at TEXT
);
CREATE INDEX deployment_smoke_checks_release ON deployment_smoke_checks(release_id, rollout_job_id);

CREATE TRIGGER deployment_smoke_check_on_success
AFTER UPDATE OF status ON jobs
WHEN OLD.status != 'succeeded' AND NEW.status = 'succeeded'
    AND NEW.job_type IN ('release.promote','release.rollback','cluster.application.apply')
BEGIN
    INSERT OR IGNORE INTO deployment_smoke_checks(rollout_job_id,environment_id,release_id,check_job_id,url)
    SELECT NEW.id,r.environment_id,r.id,NEW.id || '-http-check',e.url
    FROM releases r JOIN environment_smoke_checks e ON e.environment_id=r.environment_id
    WHERE NEW.job_type IN ('release.promote','release.rollback')
      AND r.id=json_extract(NEW.payload_json,'$.release_id') AND r.status='active'
    UNION ALL
    SELECT NEW.id,a.environment_id,NULL,NEW.id || '-http-check',e.url
    FROM kubernetes_applications a JOIN environment_smoke_checks e ON e.environment_id=a.environment_id
    WHERE NEW.job_type='cluster.application.apply'
      AND a.id=json_extract(NEW.payload_json,'$.application_id')
      AND a.job_id=NEW.id AND a.status='ready';

    INSERT OR IGNORE INTO jobs(id,job_type,payload_json,idempotency_key,created_at,updated_at)
    SELECT check_job_id,'deployment.http_check',json_object('rollout_job_id',rollout_job_id),
           check_job_id,NEW.updated_at,NEW.updated_at
    FROM deployment_smoke_checks WHERE rollout_job_id=NEW.id;
END;

CREATE VIEW deployment_smoke_check_results AS
SELECT c.rollout_job_id,c.release_id,
       json_object('status',CASE WHEN c.status='pending' AND j.status IN ('canceled','failed')
                          THEN j.status ELSE c.status END,
                   'http_status',c.http_status,'detail',c.detail,'checked_at',c.checked_at) summary_json
FROM deployment_smoke_checks c JOIN jobs j ON j.id=c.check_job_id;
