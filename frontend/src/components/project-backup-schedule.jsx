import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../lib/api'
import { formatTime } from '../lib/utils'
import { Button, Dialog, ErrorState, Input, Status } from './ui'

const timestamp = (seconds) => formatTime(new Date(seconds * 1000).toISOString())

export function ProjectBackupSchedule({ path, data, created, onChange }) {
  const client = useQueryClient()
  const [draft, setDraft] = useState(null)
  const { settings, latest, last_uploaded: uploaded, remote_configured: configured, drill, drill_overdue: drillOverdue } = data?.schedule || {}
  const active = ['queued', 'snapshot', 'upload'].includes(latest?.phase)
  const refresh = async () => {
    await Promise.all([onChange(), client.invalidateQueries({ queryKey: ['issues'] })])
  }
  const save = useMutation({
    mutationFn: () => api(`${path}/schedule`, { method: 'PUT', body: draft }),
    onSuccess: async () => { await refresh(); setDraft(null) },
  })
  const run = useMutation({
    mutationFn: () => api(`${path}/schedule`, { method: 'POST' }),
    onSuccess: refresh,
  })
  function close() {
    if (save.isPending) return
    setDraft(null)
    save.reset()
  }

  return <section className="space-y-3 rounded-[var(--radius-sm)] border p-3" aria-labelledby="scheduled-backups-title">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h4 id="scheduled-backups-title" className="text-sm font-semibold">Scheduled off-host backups</h4>
        {!configured && <p className="mt-1 text-xs text-muted">Configure an S3-compatible backup bucket in the bundled stack.</p>}
        {settings?.enabled && <p className="mt-1 text-xs text-muted">Daily at {String(settings.hour_utc).padStart(2, '0')}:00 UTC. Keep {settings.retain} successful scheduled copies.</p>}
      </div>
      {(configured || settings?.enabled) && <Button size="sm" variant="secondary"
        onClick={() => setDraft({ enabled: settings?.enabled ?? false, hour_utc: settings?.hour_utc ?? 3, retain: settings?.retain ?? 7, drill_interval_days: drill?.interval_days ?? 0 })}>
        Configure schedule
      </Button>}
    </div>
    {settings?.enabled && <div className="space-y-2 text-sm text-muted">
      <p>Next run {timestamp(settings.next_at)}. {uploaded ? `Last off-host backup ${timestamp(uploaded)}.` : 'No successful off-host backup yet.'}</p>
      {drill && <p role="status">
        Restore drill every {drill.interval_days} day(s). {drill.operation_id ? 'Verification running.' : `Next drill ${timestamp(drill.next_at)}.`}
        {' '}{drill.verified_at ? `Last verified ${timestamp(drill.verified_at)}.` : 'No scheduled drill has passed yet.'}
        {drill.error && ` ${drill.error}`}
      </p>}
      {latest && <p className="flex flex-wrap items-center gap-2" role="status">Latest run <Status value={latest.phase} />{latest.error && <span>{latest.error}</span>}</p>}
      {(settings.missed_at || latest?.error || drill?.error || drillOverdue || !configured) && <Link className="inline-flex min-h-9 items-center underline" to="/issues?category=backup">View backup alerts</Link>}
      <Button size="sm" variant="secondary" disabled={!data.image || !configured || !created || data.busy || active} loading={run.isPending}
        onClick={() => run.mutate()}>Run scheduled backup now</Button>
      {run.error && <ErrorState error={run.error} />}
    </div>}
    <Dialog open={Boolean(draft)} onClose={close} title="Schedule off-host backups"
      description="DEEPLOi can stop the project cluster briefly during this one-hour maintenance window."
      actions={<>
        <Button variant="secondary" disabled={save.isPending} onClick={close}>Cancel</Button>
        <Button type="submit" form="project-backup-schedule" loading={save.isPending}>Save schedule</Button>
      </>}>
      {draft && <form id="project-backup-schedule" className="space-y-3" onSubmit={(event) => { event.preventDefault(); save.mutate() }}>
        <label className="flex min-h-10 items-center gap-2 text-sm">
          <input type="checkbox" checked={draft.enabled} disabled={!configured && !settings?.enabled}
            onChange={(event) => setDraft({ ...draft, enabled: event.target.checked })} />
          Enable daily backups
        </label>
        <Input label="Start hour (UTC)" type="number" min={0} max={23} required value={draft.hour_utc}
          onChange={(event) => setDraft({ ...draft, hour_utc: event.target.value === '' ? '' : Number(event.target.value) })} />
        <Input label="Successful backups to keep" type="number" min={2} max={30} required value={draft.retain}
          onChange={(event) => setDraft({ ...draft, retain: event.target.value === '' ? '' : Number(event.target.value) })} />
        <Input label="Restore drill interval in days" type="number" min={0} max={90} required value={draft.drill_interval_days}
          hint="Use 0 to disable. A drill verifies the local copy of the latest successful off-host backup."
          onChange={(event) => setDraft({ ...draft, drill_interval_days: event.target.value === '' ? '' : Number(event.target.value) })} />
        {save.error && <ErrorState error={save.error} />}
      </form>}
    </Dialog>
  </section>
}
