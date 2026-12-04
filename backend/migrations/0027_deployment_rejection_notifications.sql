CREATE TRIGGER notify_deployment_rejected
AFTER INSERT ON deployment_rejections
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path)
    SELECT t.fingerprint,'deployment.docker.rejected',p.name,e.name,
           '/projects/groups/'||p.group_id||'#approval-history-panel'
    FROM notification_target t
    JOIN releases r ON r.id=NEW.docker_release_id
    JOIN environments e ON e.id=r.environment_id
    JOIN projects p ON p.id=r.project_id
    WHERE p.group_id IS NOT NULL
    UNION ALL
    SELECT t.fingerprint,'deployment.kubernetes.rejected',k.application,e.name,
           '/projects/groups/'||p.group_id||'#approval-history-panel'
    FROM notification_target t
    JOIN kubernetes_deployment_requests k ON k.id=NEW.kubernetes_request_id
    JOIN environments e ON e.id=k.environment_id
    JOIN projects p ON p.id=e.project_id
    WHERE p.group_id IS NOT NULL;
END;

DROP TRIGGER notify_kubernetes_apply;
CREATE TRIGGER notify_kubernetes_apply
AFTER UPDATE OF status ON jobs
WHEN NEW.status IN ('succeeded','failed') AND NEW.status!=OLD.status AND NEW.job_type='cluster.application.apply'
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path)
    SELECT t.fingerprint,'deployment.kubernetes.'||CASE WHEN a.status='approval_blocked' THEN 'approval_blocked' ELSE NEW.status END,
           a.application,a.namespace,'/clusters?focus='||a.cluster_id
    FROM notification_target t JOIN kubernetes_applications a ON a.job_id=NEW.id
    WHERE a.status!='approval_blocked' OR NOT EXISTS (
        SELECT 1 FROM kubernetes_deployment_requests k
        JOIN deployment_rejections d ON d.kubernetes_request_id=k.id
        WHERE k.job_id=NEW.id
    );
END;
