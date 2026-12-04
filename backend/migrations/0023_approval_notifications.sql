ALTER TABLE notification_deliveries ADD COLUMN approval_ref TEXT;
ALTER TABLE notification_deliveries ADD COLUMN approval_revision INTEGER;

CREATE VIEW pending_approval_notifications AS
SELECT 'deployment.docker.approval_pending' event,
       s.release_id approval_ref, s.approval_revision, s.environment_id,
       p.name subject, e.name scope,
       '/projects/groups/'||s.group_id||'#project-releases' path
FROM release_approval_status s
JOIN releases r ON r.id=s.release_id
JOIN projects p ON p.id=r.project_id
JOIN environments e ON e.id=s.environment_id
WHERE s.group_id IS NOT NULL AND p.status!='pending_deletion'
  AND e.runtime_engine='docker' AND s.status='ready' AND s.approval_count<s.required_reviewers
  AND NOT EXISTS (SELECT 1 FROM branch_previews b WHERE b.environment_id=s.environment_id)
UNION ALL
SELECT 'deployment.kubernetes.approval_pending', s.id, s.approval_revision, s.environment_id,
       s.application, s.environment_name, '/projects/groups/'||s.group_id||'#kubernetes-approvals'
FROM kubernetes_deployment_review_status s
WHERE s.group_id IS NOT NULL AND s.superseded_at IS NULL AND s.job_id IS NULL
  AND s.policy_revision=s.approval_revision AND s.approval_count<s.required_reviewers;

DROP TRIGGER notify_docker_release;
CREATE TRIGGER notify_docker_release
AFTER UPDATE OF status ON releases
WHEN NEW.status!=OLD.status AND (
    NEW.status IN ('active','failed') OR
    (NEW.status='ready' AND EXISTS (
        SELECT 1 FROM environments WHERE id=NEW.environment_id AND approval_required=1 AND required_reviewers=0
    ))
)
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path)
    SELECT t.fingerprint,'deployment.docker.'||NEW.status,p.name,e.name,'/projects/'||p.id||'/releases/'||NEW.id
    FROM notification_target t JOIN projects p ON p.id=NEW.project_id JOIN environments e ON e.id=NEW.environment_id;
END;

CREATE TRIGGER notify_docker_pending_approvals
AFTER UPDATE OF status ON releases
WHEN NEW.status='ready' AND OLD.status!='ready'
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path,approval_ref,approval_revision)
    SELECT t.fingerprint,n.event,n.subject,n.scope,n.path,n.approval_ref,n.approval_revision
    FROM notification_target t JOIN pending_approval_notifications n
    WHERE n.event='deployment.docker.approval_pending' AND n.approval_ref=NEW.id;
END;

CREATE TRIGGER notify_docker_updated_approval_rule
AFTER UPDATE OF approval_revision ON environments
WHEN NEW.approval_revision!=OLD.approval_revision AND NEW.runtime_engine='docker' AND NEW.required_reviewers>0
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path,approval_ref,approval_revision)
    SELECT t.fingerprint,n.event,n.subject,n.scope,n.path,n.approval_ref,n.approval_revision
    FROM notification_target t JOIN pending_approval_notifications n
    WHERE n.event='deployment.docker.approval_pending' AND n.environment_id=NEW.id;
END;

CREATE TRIGGER notify_kubernetes_pending_approvals
AFTER INSERT ON kubernetes_deployment_requests
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path,approval_ref,approval_revision)
    SELECT t.fingerprint,n.event,n.subject,n.scope,n.path,n.approval_ref,n.approval_revision
    FROM notification_target t JOIN pending_approval_notifications n
    WHERE n.event='deployment.kubernetes.approval_pending' AND n.approval_ref=NEW.id;
END;

DROP TRIGGER notify_kubernetes_apply;
CREATE TRIGGER notify_kubernetes_apply
AFTER UPDATE OF status ON jobs
WHEN NEW.status IN ('succeeded','failed') AND NEW.status!=OLD.status AND NEW.job_type='cluster.application.apply'
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path)
    SELECT t.fingerprint,'deployment.kubernetes.'||CASE WHEN a.status='approval_blocked' THEN 'approval_blocked' ELSE NEW.status END,
           a.application,a.namespace,'/clusters?focus='||a.cluster_id
    FROM notification_target t JOIN kubernetes_applications a ON a.job_id=NEW.id;
END;
