CREATE TABLE kubernetes_deployment_requests (
  id TEXT PRIMARY KEY,
  environment_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
  cluster_id TEXT NOT NULL,
  application TEXT NOT NULL,
  namespace TEXT NOT NULL,
  manifest_hash TEXT NOT NULL,
  source_manifest TEXT,
  branch_review_id TEXT,
  commit_sha TEXT,
  review_summary_json TEXT NOT NULL,
  requested_by TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  policy_revision INTEGER NOT NULL,
  base_job_id TEXT,
  job_id TEXT UNIQUE,
  superseded_at TEXT,
  started_at TEXT,
  created_at TEXT NOT NULL
);

CREATE UNIQUE INDEX kubernetes_one_pending_request
ON kubernetes_deployment_requests(environment_id)
WHERE job_id IS NULL AND superseded_at IS NULL;

CREATE TABLE kubernetes_deployment_votes (
  request_id TEXT NOT NULL REFERENCES kubernetes_deployment_requests(id) ON DELETE CASCADE,
  reviewer_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at TEXT NOT NULL,
  PRIMARY KEY (request_id, reviewer_id)
);

CREATE VIEW kubernetes_deployment_review_status AS
SELECT d.*, p.group_id, e.required_reviewers, e.approval_revision,
       e.name environment_name, c.name cluster_name,
       (SELECT COUNT(*) FROM kubernetes_deployment_votes v JOIN users u ON u.id=v.reviewer_id
        WHERE v.request_id=d.id AND u.id!=d.requested_by
        AND (u.role='owner' OR EXISTS (
          SELECT 1 FROM project_memberships m WHERE m.user_id=u.id AND m.group_id=p.group_id AND m.role='admin'
        ))) approval_count
FROM kubernetes_deployment_requests d
JOIN environments e ON e.id=d.environment_id AND e.runtime_engine='kubernetes'
  AND e.cluster_id=d.cluster_id AND e.kubernetes_namespace=d.namespace
JOIN projects p ON p.id=e.project_id AND p.slug=d.application AND p.status!='pending_deletion'
JOIN clusters c ON c.id=d.cluster_id;

CREATE TRIGGER kubernetes_review_reset_on_placement
AFTER UPDATE OF cluster_id, kubernetes_namespace ON environments
WHEN OLD.cluster_id IS NOT NEW.cluster_id OR OLD.kubernetes_namespace IS NOT NEW.kubernetes_namespace
BEGIN
  UPDATE environments SET approval_revision=approval_revision+1 WHERE id=NEW.id;
END;

CREATE TRIGGER kubernetes_review_reset_on_source_rename
AFTER UPDATE OF slug ON projects
WHEN OLD.slug!=NEW.slug
BEGIN
  UPDATE environments SET approval_revision=approval_revision+1 WHERE project_id=NEW.id;
END;

CREATE TRIGGER kubernetes_votes_revoke_on_role_change
AFTER UPDATE OF role ON project_memberships
WHEN OLD.role='admin' AND NEW.role!='admin'
BEGIN
  DELETE FROM kubernetes_deployment_votes WHERE reviewer_id=OLD.user_id AND request_id IN
    (SELECT d.id FROM kubernetes_deployment_requests d JOIN environments e ON e.id=d.environment_id
     JOIN projects p ON p.id=e.project_id WHERE p.group_id=OLD.group_id);
END;

CREATE TRIGGER kubernetes_votes_revoke_on_removal
AFTER DELETE ON project_memberships
WHEN OLD.role='admin'
BEGIN
  DELETE FROM kubernetes_deployment_votes WHERE reviewer_id=OLD.user_id AND request_id IN
    (SELECT d.id FROM kubernetes_deployment_requests d JOIN environments e ON e.id=d.environment_id
     JOIN projects p ON p.id=e.project_id WHERE p.group_id=OLD.group_id);
END;

CREATE TRIGGER kubernetes_review_reset_on_cluster_connection_change
AFTER UPDATE OF server_url, context_name ON clusters
WHEN OLD.server_url IS NOT NEW.server_url OR OLD.context_name IS NOT NEW.context_name
BEGIN
  UPDATE environments SET approval_revision=approval_revision+1 WHERE cluster_id=NEW.id;
END;
