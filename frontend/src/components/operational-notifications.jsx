import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../lib/api'
import { formatTime } from '../lib/utils'
import { Button, Card, ErrorState, LoadingState } from './ui'

const events = {
  'deployment.docker.rejected': 'Docker or Compose deployment rejected',
  'deployment.docker.active': 'Docker or Compose release promoted',
  'deployment.docker.approval_escalated': 'Docker or Compose approval escalated',
  'deployment.docker.approval_reminder': 'Docker or Compose approval reminder',
  'deployment.docker.approval_pending': 'Docker or Compose release needs reviewers',
  'deployment.docker.ready': 'Docker or Compose release awaits approval',
  'deployment.docker.failed': 'Docker or Compose release failed',
  'deployment.docker.promotion_failed': 'Docker or Compose promotion failed',
  'deployment.kubernetes.approval_escalated': 'Kubernetes approval escalated',
  'deployment.kubernetes.approval_reminder': 'Kubernetes approval reminder',
  'deployment.kubernetes.approval_pending': 'Kubernetes plan needs reviewers',
  'deployment.kubernetes.approval_blocked': 'Kubernetes deployment held for approval',
  'deployment.kubernetes.rejected': 'Kubernetes deployment rejected',
  'deployment.kubernetes.succeeded': 'Kubernetes deployment succeeded',
  'deployment.kubernetes.failed': 'Kubernetes deployment failed',
  'backup.offhost.ready': 'Off-host backup uploaded',
  'backup.offhost.failed': 'Off-host backup failed',
  'backup.offhost.retrying': 'Off-host upload will retry',
  'backup.offhost.missed': 'Scheduled backup missed',
  'backup.database.ready': 'Database snapshot created',
  'notification.test': 'Test notification',
}
const labels = { delivered: 'Delivered', pending: 'Pending', failed: 'Failed' }
const tones = { delivered: 'text-success', pending: 'text-muted', failed: 'text-danger' }

export function OperationalNotifications() {
  const [open, setOpen] = useState(false)
  const client = useQueryClient()
  const history = useQuery({
    queryKey: ['operational-notifications'],
    queryFn: () => api('/notifications'),
    enabled: open,
    refetchInterval: open ? 5000 : false,
  })
  const test = useMutation({
    mutationFn: () => api('/notifications/test', { method: 'POST' }),
    onSuccess: () => client.invalidateQueries({ queryKey: ['operational-notifications'] }),
  })

  return <Card id="operational-notifications">
    <details onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className="min-h-11 cursor-pointer py-2 text-lg font-semibold">Deployment and backup notifications</summary>
      {open && <div className="space-y-4 pt-3">
        {history.isPending ? <LoadingState label="Loading notification history" />
          : history.error ? <ErrorState error={history.error} retry={history.refetch} />
          : <>
            <div className="flex flex-wrap items-center justify-between gap-3">
              {history.data.configured
                ? <p className="text-sm text-muted">HTTPS webhook configured.</p>
                : <p className="break-words text-sm text-muted">Set <code>DEPLJ_NOTIFICATIONS_WEBHOOK_URL</code> on this installation to enable delivery.</p>}
              {history.data.configured && <Button variant="secondary" size="sm" loading={test.isPending} onClick={() => test.mutate()}>Send test notification</Button>}
            </div>
            {history.data.configured && Number.isInteger(history.data.approval_reminder_hours) && <p className="text-sm text-muted">
              {history.data.approval_reminder_hours === 0
                ? 'Approval reminders are disabled.'
                : `Pending approval reminders repeat every ${history.data.approval_reminder_hours} ${history.data.approval_reminder_hours === 1 ? 'hour' : 'hours'}.`}
            </p>}
            {test.error && <ErrorState error={test.error} />}
            {test.isSuccess && <p role="status" className="text-sm text-success">Test notification queued.</p>}
            {history.data.items.length === 0 ? <p className="text-sm text-muted">No deliveries recorded yet.</p>
              : <ul aria-label="Recent notification deliveries" className="divide-y rounded border">
                {history.data.items.map((item) => <li key={item.id} className="space-y-1 px-3 py-2">
                  <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                    <span className="text-sm font-medium">{events[item.event] || item.event}</span>
                    <span className={`text-xs font-medium ${tones[item.status]}`}>{labels[item.status]}</span>
                  </div>
                  <p className="break-words text-sm text-muted">{item.subject}{item.scope ? ` / ${item.scope}` : ''}</p>
                  <p className="text-xs tabular-nums text-muted">{formatTime(item.created_at * 1000)} / {item.attempts} {item.attempts === 1 ? 'attempt' : 'attempts'}</p>
                  {item.last_error && <p className="text-xs text-muted">{item.last_error}</p>}
                  {item.event !== 'notification.test' && item.path !== '/settings' && <Link to={item.path} className="inline-flex min-h-8 items-center text-sm font-medium text-accent-strong underline">Open details</Link>}
                </li>)}
              </ul>}
          </>}
      </div>}
    </details>
  </Card>
}
