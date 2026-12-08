import { ProjectBackupDrillButton } from './project-backup-drill'
import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import { formatTime } from '../lib/utils'
import { ProjectBackupSchedule } from './project-backup-schedule'
import { Button, Dialog, ErrorState, Status } from './ui'

const downloadStyle = 'inline-flex min-h-9 items-center rounded-[var(--radius-sm)] border px-3 text-xs font-semibold hover:bg-surface-muted'

export function ProjectK3sBackups({ path, data, error, created, onChange, lifecycleBusy }) {
  const [backup, setBackup] = useState(null)
  const client = useQueryClient()
  const operation = data?.operation
  const items = data?.items || []
  const locked = data?.busy || lifecycleBusy
  const action = useMutation({
    mutationFn: (backupId) => backupId
      ? api(`${path}/${backupId}/restore`, { method: 'POST', body: { confirm: `restore:${backupId}` } })
      : api(path, { method: 'POST' }),
    onSuccess: async () => {
      await onChange()
      void client.invalidateQueries({ queryKey: ['clusters'] })
      setBackup(null)
    },
  })

  function close() {
    if (action.isPending) return
    setBackup(null)
    action.reset()
  }

  return <section className="space-y-3 border-t pt-4" aria-labelledby="project-k3s-backups-title">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h3 id="project-k3s-backups-title" className="text-base font-semibold">Backups</h3>
        <p className="mt-1 text-sm text-muted">Encrypted copies of k3s state and default local-path volume data. Creating a backup temporarily stops this cluster.</p>
      </div>
      {data?.image && <Button variant="secondary" disabled={!created || locked}
        loading={action.isPending && !backup} onClick={() => action.mutate(null)}>Create backup</Button>}
    </div>
    {!data?.image && !error && <p className="text-sm text-muted">Set <code>DEPLJ_PROJECT_BACKUP_AGE_KEY</code> on the bundled stack to enable backup and restore.</p>}
    {error && <ErrorState error={error} />}
    {action.error && !backup && <ErrorState error={action.error} />}
    <div role="status" className="space-y-2">
      {operation && <p className="flex flex-wrap items-center gap-2 text-sm text-muted">
        {operation.kind === 'restore' ? 'Restore' : operation.kind === 'drill' ? 'Restore drill' : operation.kind === 'upgrade' ? 'k3s upgrade' : operation.kind === 'rollback' ? 'k3s rollback' : 'Backup'} <Status value={operation.status} />
        {operation.detail && <span>{operation.detail}</span>}
      </p>}
      {operation?.kind === 'restore' && operation.status === 'succeeded' && !data?.busy &&
        <p className="text-sm text-muted">Use Connect cluster or Reconnect cluster when running to verify access from DEEPLOi.</p>}
    </div>
    {data?.last_drill && <p className="text-sm text-muted">
      Last verified restore drill {formatTime(data.last_drill.verified_at)}.
      {' '}{data.last_drill.volumes} local volume(s) checked.
      {data.last_drill.external_volumes > 0 && ` External volumes to verify separately: ${data.last_drill.external_volumes}.`}
    </p>}
    {items.length > 0 && <p className="text-xs text-muted">A drill checks the Kubernetes API and copied local volumes in a disposable, offline cluster.</p>}
    {items.length > 0 ? <ul className="divide-y rounded-[var(--radius-sm)] border">
      {items.map((item) => <li key={item.id} className="flex flex-wrap items-center justify-between gap-3 p-3">
        <div className="min-w-0">
          <p className="text-sm font-semibold">{formatTime(item.created_at)}{item.kind === 'recovery' && ' (pre-restore copy)'}{item.kind === 'pre-upgrade' && ' (pre-upgrade copy)'}{item.kind === 'pre-rollback' && ' (pre-rollback copy)'}{item.kind === 'scheduled' && ' (scheduled)'}</p>
          <p className="break-all text-xs text-muted">{item.image.split('@')[0]} / {new Intl.NumberFormat(undefined, { style: 'unit', unit: 'megabyte', maximumFractionDigits: 1 }).format(item.size / 1_000_000)}</p>
          {item.external_volumes !== 0 && <p className="mt-1 text-xs text-muted">
            {item.external_volumes == null ? 'External storage could not be checked. Back it up separately.' : `${item.external_volumes} volume(s) outside default local-path storage need separate backups.`}
          </p>}
        </div>
        <div className="flex flex-wrap gap-2">
          <a className={downloadStyle} href={`/api${path}/${item.id}/download`}>Download</a>
          <a className={downloadStyle} href={`/api${path}/${item.id}/manifest`}>Manifest</a>
          <Button size="sm" variant="secondary" disabled={locked || item.image !== data.image}
            title={item.image !== data.image ? 'Restore requires the original bundled k3s image.' : undefined}
            onClick={() => { action.reset(); setBackup(item) }}>Restore</Button>
          <ProjectBackupDrillButton path={path} backup={item} disabled={locked || item.image !== data.image} onQueued={onChange} />
        </div>
      </li>)}
    </ul> : data?.image && <p className="text-sm text-muted">No backups yet. Creating one briefly stops this cluster.</p>}
    <ProjectBackupSchedule path={path} data={data} created={created} onChange={onChange} />
    <Dialog open={Boolean(backup)} onClose={close} title="Restore dedicated k3s cluster?"
      description="Restore replaces the cluster’s Kubernetes state and default local-path data with this backup."
      destructive actions={<>
        <Button variant="secondary" disabled={action.isPending} onClick={close}>Cancel</Button>
        <Button variant="danger" loading={action.isPending} onClick={() => action.mutate(backup.id)}>Restore cluster</Button>
      </>}>
      {backup && <div className="space-y-2 text-sm text-muted">
        <p>{formatTime(backup.created_at)} / {backup.image.split('@')[0]}</p>
        <p>DEEPLOi saves an encrypted recovery copy of the current data before switching to the restored cluster.</p>
      </div>}
      {action.error && <div className="mt-3"><ErrorState error={action.error} /></div>}
    </Dialog>
  </section>
}
