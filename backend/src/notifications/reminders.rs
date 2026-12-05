use anyhow::Result;
use sqlx::SqlitePool;

pub(super) const DEFAULT_HOURS: u32 = 24;
pub(super) const ENV_KEY: &str = "DEPLJ_NOTIFICATIONS_APPROVAL_REMINDER_HOURS";

pub(super) fn interval_hours() -> u32 {
    let Ok(value) = std::env::var(ENV_KEY) else {
        return DEFAULT_HOURS;
    };
    value.trim().parse().unwrap_or_else(|_| {
        tracing::warn!(
            setting = ENV_KEY,
            default_hours = DEFAULT_HOURS,
            "Approval reminder interval must be a nonnegative whole number of hours"
        );
        DEFAULT_HOURS
    })
}

pub(super) async fn enqueue_due(db: &SqlitePool, target: &str, hours: u32, now: i64) -> Result<()> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let configured: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM notification_target WHERE fingerprint=?)")
            .bind(target)
            .fetch_one(&mut *tx)
            .await?;
    if !configured {
        return Ok(());
    }

    sqlx::query(
        "DELETE FROM approval_reminder_state AS s
         WHERE s.target!=? OR NOT EXISTS (
             SELECT 1 FROM pending_approval_notifications p
             WHERE p.event=s.event AND p.approval_ref=s.approval_ref AND p.approval_revision=s.approval_revision
         )",
    )
    .bind(target)
    .execute(&mut *tx)
    .await?;

    // A work item already recorded by the webhook starts from its initial alert,
    // including across upgrades. Otherwise it starts aging when first observed.
    sqlx::query(
        "INSERT INTO approval_reminder_state(target,event,approval_ref,approval_revision,last_alert_at)
         SELECT ?1,p.event,p.approval_ref,p.approval_revision,COALESCE(
             (SELECT MAX(CASE WHEN d.status='delivered' THEN COALESCE(d.finished_at,d.created_at)
                              ELSE d.created_at END)
              FROM notification_deliveries d
              WHERE d.target=?1 AND d.event=p.event AND d.approval_ref=p.approval_ref AND d.approval_revision=p.approval_revision),
             ?2
         )
         FROM pending_approval_notifications p WHERE p.approval_ref IS NOT NULL
         ON CONFLICT(target,event,approval_ref,approval_revision) DO NOTHING",
    )
    .bind(target)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO notification_deliveries(target,event,subject,scope,path,approval_ref,approval_revision,created_at)
         SELECT s.target,replace(p.event,'.approval_pending','.approval_escalated'),
                p.subject,p.scope,p.path,p.approval_ref,p.approval_revision,?2
         FROM approval_reminder_state s JOIN pending_approval_notifications p
           ON p.event=s.event AND p.approval_ref=s.approval_ref AND p.approval_revision=s.approval_revision
         WHERE s.target=?1 AND s.escalated_at IS NULL AND p.escalate_at<=?2
         ORDER BY p.escalate_at,s.event,s.approval_ref",
    )
    .bind(target)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    // The insert trigger advances the schedule in the same transaction. An
    // undelivered alert already in the queue gets its usual retries first.
    sqlx::query(
        "INSERT INTO notification_deliveries(target,event,subject,scope,path,approval_ref,approval_revision,created_at)
         SELECT s.target,replace(p.event,'.approval_pending','.approval_reminder'),
                p.subject,p.scope,p.path,p.approval_ref,p.approval_revision,?2
         FROM approval_reminder_state s JOIN pending_approval_notifications p
           ON p.event=s.event AND p.approval_ref=s.approval_ref AND p.approval_revision=s.approval_revision
         WHERE s.target=?1 AND ?4>0 AND s.last_alert_at<=?3
           AND NOT EXISTS (
               SELECT 1 FROM notification_deliveries d
               WHERE d.target=s.target AND d.approval_ref=s.approval_ref AND d.approval_revision=s.approval_revision
                 AND d.status='pending' AND d.event IN (s.event, replace(s.event,'.approval_pending','.approval_reminder'))
           )
         ORDER BY s.last_alert_at,s.event,s.approval_ref",
    )
    .bind(target)
    .bind(now)
    .bind(now - i64::from(hours) * 3600)
    .bind(hours)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
