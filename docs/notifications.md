# Deployment and backup notifications

DEEPLOi can send a JSON webhook when deployments, approval decisions, or scheduled off-host backups need attention. Configure these variables on the main DEEPLOi service in Docker Compose or Portainer and redeploy.

```dotenv
DEPLJ_NOTIFICATIONS_WEBHOOK_URL=https://notifications.example.com/deplj
DEPLJ_NOTIFICATIONS_WEBHOOK_TOKEN=
DEPLJ_NOTIFICATIONS_APPROVAL_REMINDER_HOURS=24
```

The repository’s Compose and Portainer stacks pass these variables to the service. In a custom stack, add them to the DEEPLOi service’s `environment` as well as the stack’s environment values.

The URL must use HTTPS. The token is optional and is sent as a bearer credential. Use an endpoint you control or trust, since it receives application names and links to your installation. A receiver must understand the generic payload below. Use a webhook relay to transform it for services with their own payload formats.

Open **Settings → Deployment and backup notifications**, then select **Send test notification**. The newest 25 delivery records show whether the receiver accepted each attempt. A receiver returns HTTP 2xx to acknowledge delivery. Connection errors, HTTP 429, and HTTP 5xx are retried up to four total attempts. The receiver can use the stable `X-DEPLj-Delivery` header or the JSON `id` to deduplicate retries.

## Events

| Workflow | Events |
| --- | --- |
| Docker and Compose | `deployment.docker.ready` for the manual promotion setting, `deployment.docker.active` after promotion, `deployment.docker.failed` on release failure, and `deployment.docker.promotion_failed` after promotion retries are exhausted |
| Docker and Compose approval rules | `deployment.docker.approval_pending` when a ready release needs reviews, including after a rule change, and `deployment.docker.approval_reminder` while a review is still pending |
| Kubernetes | `deployment.kubernetes.approval_pending` when a plan is submitted for review, `deployment.kubernetes.approval_reminder` while reviews are still needed, `deployment.kubernetes.succeeded` or `deployment.kubernetes.failed` after apply, and `deployment.kubernetes.approval_blocked` when the worker holds an apply that no longer meets its rule |
| Deployment rejections | `deployment.docker.rejected` or `deployment.kubernetes.rejected` when a reviewer rejects a deployment. The alert links to **Approval history** in the project. |
| Scheduled off-host project backups | `backup.offhost.ready` after upload, `backup.offhost.retrying` on the first upload failure for a run, `backup.offhost.failed` if the run fails, and `backup.offhost.missed` if a scheduled run could not start |
| Control-plane backup | `backup.database.ready` when DEEPLOi creates a SQLite snapshot for download |

Scheduled restore drill failures emit `backup.restore_drill.failed` and link to
the project's Backups panel. Overdue drills appear in **Issues**.

Approval events use the same receiver and link to the project’s review section.
They are recorded for new requests and newly pending Docker releases while
the receiver is configured. If a request is approved, superseded, or otherwise
resolved before an attempt, DEEPLOi drops the queued alert. Deployment alerts
share the installation’s webhook, so use a receiver intended for the teams
that review releases.

Rejections are recorded once per review and delivered through the same webhook.
The payload includes the deployment and environment names. Project members can
read the rejection reason in Approval history after signing in.

### Approval reminders

`DEPLJ_NOTIFICATIONS_APPROVAL_REMINDER_HOURS` sets the delay before the first
reminder and the interval between reminders. The default is **24 hours**.
Use a positive whole number of hours to change it, or **0** to disable reminders.
The initial approval alert is still sent when reminders are disabled.

Reminders use the configured webhook and apply to Docker/Compose and Kubernetes
environments with a reviewer rule. The timer survives restarts. Approvals
already waiting when reminders are enabled use their recorded alert time
when available, or start their timer when first observed. After downtime,
DEEPLOi queues one due reminder per pending approval. Each delivery uses the
same retry and deduplication behavior as other alerts. Reminders stop once
enough reviewers approve, the request is superseded, or the rule changes.

A scheduled run requested through **Run now** follows the same off-host notification flow. Manual local k3s snapshots, restores, and restore drills report their status in the project’s **Backups** panel.

```json
{
  "id": "30f63321202291bf9ffe7757f0e528ee",
  "event": "deployment.docker.active",
  "subject": "Studio",
  "scope": "Production",
  "occurred_at": "2026-12-04T14:00:00+00:00",
  "url": "https://deploy.example.com/projects/source-id/releases/release-id"
}
```

Delivery runs separately from deployment and backup jobs. Events are recorded while the receiver is configured. Changing or disabling the URL invalidates pending deliveries to that receiver. Delivery records omit the receiver address, token, response body, and workload credentials.

### Overdue approval escalation

Set **Escalate after (hours)** in the environment’s approval rule.
DEEPLOi sends `deployment.docker.approval_escalated` or
`deployment.kubernetes.approval_escalated` through the same webhook once an
open review crosses that threshold and still needs reviewers. You can route
these event types to an escalation channel in your webhook receiver.
Escalations work with reminders disabled. Resolved or expired requests are
removed from the notification queue before the next delivery attempt.
