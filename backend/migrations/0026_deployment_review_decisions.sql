CREATE TABLE deployment_rejections (
    docker_release_id TEXT UNIQUE REFERENCES releases(id) ON DELETE CASCADE,
    kubernetes_request_id TEXT UNIQUE REFERENCES kubernetes_deployment_requests(id) ON DELETE CASCADE,
    CHECK ((docker_release_id IS NULL) != (kubernetes_request_id IS NULL))
);

CREATE VIEW docker_review_decisions AS
SELECT s.*, EXISTS (SELECT 1 FROM deployment_rejections d WHERE d.docker_release_id=s.release_id) approval_rejected
FROM release_approval_status s;

CREATE VIEW kubernetes_review_decisions AS
SELECT s.*, EXISTS (SELECT 1 FROM deployment_rejections d WHERE d.kubernetes_request_id=s.id) approval_rejected
FROM kubernetes_deployment_review_status s;

CREATE INDEX audit_project_deployment_reviews ON audit_events(json_extract(detail_json,'$.group_id'),id DESC)
WHERE action IN ('deployment_approval.approve','deployment_approval.reject','deployment_approval.renew',
                 'kubernetes_approval.request','kubernetes_approval.approve','kubernetes_approval.reject','kubernetes_approval.apply');

DROP VIEW pending_approval_notifications;
CREATE VIEW pending_approval_notifications AS
SELECT 'deployment.docker.approval_pending' event,
       s.release_id approval_ref, s.approval_revision, s.environment_id,
       p.name subject, e.name scope,
       '/projects/groups/'||s.group_id||'#project-releases' path, s.escalate_at
FROM docker_review_decisions s
JOIN releases r ON r.id=s.release_id
JOIN projects p ON p.id=r.project_id
JOIN environments e ON e.id=s.environment_id
WHERE s.group_id IS NOT NULL AND p.status!='pending_deletion'
  AND e.runtime_engine='docker' AND s.status='ready' AND s.approval_count<s.required_reviewers
  AND NOT s.approval_expired AND NOT s.approval_rejected
  AND NOT EXISTS (SELECT 1 FROM branch_previews b WHERE b.environment_id=s.environment_id)
UNION ALL
SELECT 'deployment.kubernetes.approval_pending', s.id, s.approval_revision, s.environment_id,
       s.application, s.environment_name, '/projects/groups/'||s.group_id||'#kubernetes-approvals', s.escalate_at
FROM kubernetes_review_decisions s
WHERE s.group_id IS NOT NULL AND s.superseded_at IS NULL AND s.job_id IS NULL
  AND s.policy_revision=s.approval_revision AND s.approval_count<s.required_reviewers
  AND NOT s.approval_expired AND NOT s.approval_rejected;
