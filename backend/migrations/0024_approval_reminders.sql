CREATE TABLE approval_reminder_state (
    target TEXT NOT NULL,
    event TEXT NOT NULL,
    approval_ref TEXT NOT NULL,
    approval_revision INTEGER NOT NULL,
    last_alert_at INTEGER NOT NULL,
    PRIMARY KEY (target,event,approval_ref,approval_revision)
);

CREATE INDEX notification_approval_lookup
    ON notification_deliveries(target,approval_ref,approval_revision,event,status,created_at)
    WHERE approval_ref IS NOT NULL;

CREATE TRIGGER advance_approval_reminder
AFTER INSERT ON notification_deliveries
WHEN NEW.event IN ('deployment.docker.approval_reminder','deployment.kubernetes.approval_reminder')
BEGIN
    UPDATE approval_reminder_state SET last_alert_at=NEW.created_at
    WHERE target=NEW.target AND event=replace(NEW.event,'.approval_reminder','.approval_pending')
        AND approval_ref=NEW.approval_ref AND approval_revision=NEW.approval_revision;
END;

CREATE TRIGGER space_reminders_after_delivery
AFTER UPDATE OF status ON notification_deliveries
WHEN NEW.approval_ref IS NOT NULL AND NEW.status='delivered' AND OLD.status!='delivered'
BEGIN
    UPDATE approval_reminder_state SET last_alert_at=MAX(last_alert_at,COALESCE(NEW.finished_at,NEW.created_at))
    WHERE target=NEW.target AND event=replace(NEW.event,'.approval_reminder','.approval_pending')
        AND approval_ref=NEW.approval_ref AND approval_revision=NEW.approval_revision;
END;
