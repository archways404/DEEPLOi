import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../lib/api'
import { formatTime } from '../lib/utils'
import { Button, Dialog, ErrorState } from './ui'

export function ProjectK3sUpgrade({ path, data, onChange, running, disabled }) {
  const [review, setReview] = useState(null)
  const [confirmed, setConfirmed] = useState(false)
  const rollback = review?.action === 'rollback'
  const change = useMutation({
    mutationFn: () => api(`${path}/${review.action}`, {
      method: 'POST', body: { ...review.request, confirmed },
    }),
    onSuccess: async () => {
      await onChange()
      setReview(null)
    },
  })

  function close() {
    if (change.isPending) return
    setReview(null)
    change.reset()
  }

  function open(action, request, backup = null) {
    change.reset()
    setConfirmed(false)
    setReview({ action, request, backup })
  }

  if (!data?.runtime_image) return null
  const recovery = data.rollback_backup
  return <section className="space-y-2 border-t pt-4" aria-labelledby="project-k3s-upgrade-title">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        <h3 id="project-k3s-upgrade-title" className="text-sm font-semibold">k3s version</h3>
        <p className="mt-1 break-all font-mono text-xs text-muted">{data.runtime_image.split('@')[0]}</p>
      </div>
      <div className="flex flex-wrap gap-2">
        {data.upgrade_available && <Button size="sm" variant="secondary"
          disabled={!running || !data.image || disabled}
          onClick={() => open('upgrade', { current: data.runtime_image, target: data.upgrade_target })}>
          Review k3s upgrade
        </Button>}
        {recovery && <Button size="sm" variant="secondary" disabled={!data.image || disabled}
          onClick={() => open('rollback', {
            current: data.runtime_image, target: recovery.image, backup_id: recovery.id, sha256: recovery.sha256,
          }, recovery)}>Review k3s rollback</Button>}
      </div>
    </div>
    {!data.upgrade_target && <p className="text-xs text-muted">Configure a pinned k3s upgrade image in the bundled stack to offer an upgrade here.</p>}
    {data.upgrade_target && !data.upgrade_available && <p className="text-xs text-muted">The configured target is not a newer patch or adjacent minor for this cluster.</p>}
    {data.upgrade_available && (!running || !data.image) &&
      <p className="text-xs text-muted">Start the cluster and configure its backup age key before upgrading.</p>}
    {recovery && !data.image && <p className="text-xs text-muted">Configure the backup age key before rolling back.</p>}
    <Dialog open={Boolean(review)} onClose={close}
      title={rollback ? 'Roll back this project k3s cluster?' : 'Upgrade this project k3s cluster?'}
      description={rollback
        ? 'This restores Kubernetes state and default local-path volume data from before the upgrade. Workloads will be interrupted.'
        : 'This stops the project cluster while DEEPLOi creates a recovery copy and verifies the upgraded cluster.'}
      destructive actions={<>
        <Button variant="secondary" disabled={change.isPending} onClick={close}>Cancel</Button>
        <Button variant="danger" loading={change.isPending} disabled={!confirmed}
          onClick={() => change.mutate()}>{rollback ? 'Roll back k3s' : 'Upgrade k3s'}</Button>
      </>}>
      {review && <div className="space-y-3 text-sm text-muted">
        <p>Current image <code className="block break-all">{review.request.current}</code></p>
        <p>Target image <code className="block break-all">{review.request.target}</code></p>
        {rollback ? <>
          <p>Restore point <strong>{formatTime(review.backup.created_at)}</strong></p>
          <p>Changes made after this restore point will be removed from the live cluster. DEEPLOi saves an encrypted copy of the current cluster before it switches over.</p>
          <p>External storage and DEEPLOi’s release history keep their current state. Verify and reconcile applications after rollback.</p>
        </> : <p>Keep enough disk space for the encrypted recovery copy and the staged volumes. Back up external storage separately.</p>}
        <label className="flex min-h-10 items-center gap-2 text-sm text-foreground">
          <input type="checkbox" checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} />
          {rollback ? 'I understand that this replaces live cluster data with the selected restore point.'
            : 'I have reviewed the target and can stop this cluster now.'}
        </label>
      </div>}
      {change.error && <div className="mt-3"><ErrorState error={change.error} /></div>}
    </Dialog>
  </section>
}
