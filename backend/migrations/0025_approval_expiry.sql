ALTER TABLE environments ADD COLUMN approval_expiry_hours INTEGER NOT NULL DEFAULT 0 CHECK (approval_expiry_hours>=0);
ALTER TABLE environments ADD COLUMN approval_escalation_hours INTEGER NOT NULL DEFAULT 0 CHECK (approval_escalation_hours>=0);
ALTER TABLE environments ADD COLUMN approval_changed_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE approval_reminder_state ADD COLUMN escalated_at INTEGER;

CREATE INDEX release_ready_event ON release_events(release_id,id DESC)
WHERE to_status='ready';

CREATE TABLE docker_approval_renewals (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    release_id TEXT NOT NULL UNIQUE REFERENCES releases(id) ON DELETE CASCADE,
    policy_revision INTEGER NOT NULL,
    opened_at INTEGER NOT NULL DEFAULT (unixepoch())
);

DROP VIEW release_approval_status;
CREATE VIEW release_approval_status AS
WITH windows AS (
    SELECT r.id release_id, e.required_reviewers, e.approval_expiry_hours, e.approval_escalation_hours,
           COALESCE(-renewal.id,e.approval_revision) approval_revision,
           r.requested_by,p.group_id,r.status,e.id environment_id,
           COALESCE(renewal.opened_at,MAX(e.approval_changed_at,COALESCE(
               (SELECT unixepoch(re.created_at) FROM release_events re
                WHERE re.release_id=r.id AND re.to_status='ready' ORDER BY re.id DESC LIMIT 1),
               unixepoch(r.updated_at),unixepoch(r.created_at),unixepoch()
           ))) opened_at
    FROM releases r JOIN projects p ON p.id=r.project_id
    JOIN environments e ON e.id=r.environment_id AND e.project_id=p.id
    LEFT JOIN docker_approval_renewals renewal ON renewal.release_id=r.id AND renewal.policy_revision=e.approval_revision
)
SELECT w.*,
       CASE WHEN w.approval_expiry_hours>0 THEN w.opened_at+w.approval_expiry_hours*3600 END expires_at,
       CASE WHEN w.approval_escalation_hours>0 THEN w.opened_at+w.approval_escalation_hours*3600 END escalate_at,
       (w.approval_expiry_hours>0 AND w.opened_at+w.approval_expiry_hours*3600<=unixepoch()) approval_expired,
       (SELECT COUNT(*) FROM release_approvals a JOIN users u ON u.id=a.reviewer_id
        WHERE a.release_id=w.release_id AND a.policy_revision=w.approval_revision AND w.requested_by IS NOT a.reviewer_id
          AND (u.role='owner' OR EXISTS (
            SELECT 1 FROM project_memberships m WHERE m.user_id=u.id AND m.group_id=w.group_id AND m.role='admin'
          ))) approval_count
FROM windows w;

DROP VIEW kubernetes_deployment_review_status;
CREATE VIEW kubernetes_deployment_review_status AS
SELECT d.*, p.group_id, e.required_reviewers, e.approval_revision,
       e.name environment_name, c.name cluster_name,
       CASE WHEN e.approval_expiry_hours>0 THEN unixepoch(d.created_at)+e.approval_expiry_hours*3600 END expires_at,
       CASE WHEN e.approval_escalation_hours>0 THEN unixepoch(d.created_at)+e.approval_escalation_hours*3600 END escalate_at,
       (e.approval_expiry_hours>0 AND unixepoch(d.created_at)+e.approval_expiry_hours*3600<=unixepoch()) approval_expired,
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

DROP VIEW pending_approval_notifications;
CREATE VIEW pending_approval_notifications AS
SELECT 'deployment.docker.approval_pending' event,
       s.release_id approval_ref, s.approval_revision, s.environment_id,
       p.name subject, e.name scope,
       '/projects/groups/'||s.group_id||'#project-releases' path, s.escalate_at
FROM release_approval_status s
JOIN releases r ON r.id=s.release_id
JOIN projects p ON p.id=r.project_id
JOIN environments e ON e.id=s.environment_id
WHERE s.group_id IS NOT NULL AND p.status!='pending_deletion'
  AND e.runtime_engine='docker' AND s.status='ready' AND s.approval_count<s.required_reviewers
  AND NOT s.approval_expired
  AND NOT EXISTS (SELECT 1 FROM branch_previews b WHERE b.environment_id=s.environment_id)
UNION ALL
SELECT 'deployment.kubernetes.approval_pending', s.id, s.approval_revision, s.environment_id,
       s.application, s.environment_name, '/projects/groups/'||s.group_id||'#kubernetes-approvals', s.escalate_at
FROM kubernetes_deployment_review_status s
WHERE s.group_id IS NOT NULL AND s.superseded_at IS NULL AND s.job_id IS NULL
  AND s.policy_revision=s.approval_revision AND s.approval_count<s.required_reviewers AND NOT s.approval_expired;

DROP TRIGGER notify_docker_updated_approval_rule;
CREATE TRIGGER mark_approval_policy_changed
AFTER UPDATE OF approval_revision ON environments
WHEN NEW.approval_revision!=OLD.approval_revision
BEGIN
    UPDATE environments SET approval_changed_at=unixepoch() WHERE id=NEW.id;
    INSERT INTO notification_deliveries(target,event,subject,scope,path,approval_ref,approval_revision)
    SELECT t.fingerprint,n.event,n.subject,n.scope,n.path,n.approval_ref,n.approval_revision
    FROM notification_target t JOIN pending_approval_notifications n
    WHERE n.event='deployment.docker.approval_pending' AND n.environment_id=NEW.id;
END;

CREATE TRIGGER notify_docker_reopened_approval
AFTER INSERT ON docker_approval_renewals
BEGIN
    INSERT INTO notification_deliveries(target,event,subject,scope,path,approval_ref,approval_revision)
    SELECT t.fingerprint,n.event,n.subject,n.scope,n.path,n.approval_ref,n.approval_revision
    FROM notification_target t JOIN pending_approval_notifications n
    WHERE n.event='deployment.docker.approval_pending' AND n.approval_ref=NEW.release_id;
END;

CREATE TRIGGER mark_approval_escalated
AFTER INSERT ON notification_deliveries
WHEN NEW.event IN ('deployment.docker.approval_escalated','deployment.kubernetes.approval_escalated')
BEGIN
    DELETE FROM notification_deliveries
    WHERE target=NEW.target AND event=replace(NEW.event,'.approval_escalated','.approval_reminder')
      AND approval_ref=NEW.approval_ref AND approval_revision=NEW.approval_revision AND status='pending';
    UPDATE approval_reminder_state SET escalated_at=NEW.created_at,last_alert_at=NEW.created_at
    WHERE target=NEW.target AND event=replace(NEW.event,'.approval_escalated','.approval_pending')
        AND approval_ref=NEW.approval_ref AND approval_revision=NEW.approval_revision;
END;

DROP TRIGGER space_reminders_after_delivery;
CREATE TRIGGER space_reminders_after_delivery
AFTER UPDATE OF status ON notification_deliveries
WHEN NEW.approval_ref IS NOT NULL AND NEW.status='delivered' AND OLD.status!='delivered'
BEGIN
    UPDATE approval_reminder_state SET last_alert_at=MAX(last_alert_at,COALESCE(NEW.finished_at,NEW.created_at))
    WHERE target=NEW.target AND event=replace(replace(NEW.event,'.approval_reminder','.approval_pending'),'.approval_escalated','.approval_pending')
        AND approval_ref=NEW.approval_ref AND approval_revision=NEW.approval_revision;
END;
