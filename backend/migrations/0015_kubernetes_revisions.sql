CREATE TABLE kubernetes_revisions (
    id TEXT PRIMARY KEY,
    application_id TEXT NOT NULL REFERENCES kubernetes_applications(id) ON DELETE CASCADE,
    environment_id TEXT,
    manifest_yaml TEXT NOT NULL,
    manifest_hash TEXT NOT NULL,
    components_json TEXT NOT NULL,
    migrations_json TEXT NOT NULL,
    desired_state_json TEXT NOT NULL,
    commit_sha TEXT,
    ready_at TEXT NOT NULL
);

CREATE INDEX kubernetes_revisions_application_ready
    ON kubernetes_revisions(application_id, ready_at DESC, id DESC);

INSERT OR IGNORE INTO kubernetes_revisions
SELECT a.job_id, a.id, a.environment_id, a.manifest_yaml, a.manifest_hash,
       a.components_json, a.migrations_json, a.desired_state_json, review.resolved_sha, a.applied_at
FROM kubernetes_applications a
LEFT JOIN kubernetes_branch_reviews review ON review.id = a.branch_review_id
WHERE a.status = 'ready' AND a.job_id IS NOT NULL AND a.applied_at IS NOT NULL
  AND a.cluster_id != 'demo-cluster-edge';

CREATE TRIGGER kubernetes_revision_on_ready
AFTER UPDATE OF status ON kubernetes_applications
WHEN NEW.status = 'ready' AND OLD.status != 'ready' AND NEW.job_id IS NOT NULL
  AND NEW.applied_at IS NOT NULL AND NEW.cluster_id != 'demo-cluster-edge'
BEGIN
    INSERT OR IGNORE INTO kubernetes_revisions VALUES (
        NEW.job_id, NEW.id, NEW.environment_id, NEW.manifest_yaml, NEW.manifest_hash,
        NEW.components_json, NEW.migrations_json, NEW.desired_state_json,
        (SELECT resolved_sha FROM kubernetes_branch_reviews WHERE id = NEW.branch_review_id),
        NEW.applied_at
    );

    DELETE FROM kubernetes_revisions WHERE application_id = NEW.id AND id NOT IN (
        SELECT id FROM kubernetes_revisions WHERE application_id = NEW.id
        ORDER BY ready_at DESC, id DESC LIMIT 20
    );
END;
