import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { api } from '../lib/api'
import { formatTime } from '../lib/utils'
import { Button, Card, Dialog, ErrorState, Status } from './ui'

export function DepljUpdates() {
  const [review, setReview] = useState(null)
  const [backupReady, setBackupReady] = useState(false)
  const query = useQuery({ queryKey: ['deplj-updates'], queryFn: () => api('/updates'), refetchInterval: 60_000 })
  const apply = useMutation({
    mutationFn: ({ version, target }) => api('/updates/apply', {
      method: 'POST',
      body: { version, target, confirm: target === 'public_demo' ? `update:public-demo:${version}` : `update:${version}` },
    }),
    onSuccess: () => setReview(null),
  })
  const update = query.data
  const release = update?.release
  const demo = review?.target === 'public_demo'
  function openReview(target) {
    apply.reset()
    setBackupReady(false)
    setReview({ version: release.version, target })
  }

  function close() {
    if (apply.isPending) return
    setReview(null)
    apply.reset()
  }

  return <Card id="deplj-updates" className="space-y-3">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 className="text-lg font-semibold">DEEPLOi updates</h2>
        {update && <p className="mt-1 text-sm text-muted">Installed version {update.current_version}</p>}
      </div>
    </div>
    {query.error && <ErrorState error={query.error} retry={query.refetch} />}
    {update && !update.enabled && <p className="text-sm text-muted">Release checks are disabled on this installation.</p>}
    {update?.enabled && !release && <p role="status" className="text-sm text-muted">Waiting for stable release information.</p>}
    {release && <div className="flex flex-wrap items-center gap-3">
      <Status value={update.available ? 'update_available' : 'up_to_date'} />
      <p className="text-sm text-muted">Stable version {release.version}. Checked {formatTime(release.checked_at)}.</p>
      <a href={release.notes_url} className="inline-flex min-h-9 items-center text-sm font-medium underline">Release notes</a>
      {update.available && update.portainer_ready &&
        <Button size="sm" onClick={() => openReview('installation')}>Review update</Button>}
    </div>}
    {update?.available && !update.portainer_ready && <p className="text-sm text-muted">
      Redeploy the stack with <code>ghcr.io/archways404/deplj:{release.version}</code>. Configure a Portainer stack webhook to request updates here.
    </p>}
    {release && update.demo_portainer_ready && <div className="flex flex-wrap items-center justify-between gap-3 border-t pt-3">
      <div>
        <h3 className="font-semibold">Public demo</h3>
        <p className="text-sm text-muted">Redeploy the separate demo stack to stable version {release.version}.</p>
      </div>
      <Button size="sm" variant="secondary" onClick={() => openReview('public_demo')}>Update public demo</Button>
    </div>}
    {apply.isSuccess && <p role="status" className="text-sm text-muted">
      {apply.variables?.target === 'public_demo'
        ? 'Portainer accepted the demo redeploy. Open the public demo after it restarts to verify its version.'
        : 'Portainer accepted the redeploy request. Refresh after DEEPLOi comes back to check the installed version.'}
    </p>}
    <Dialog open={Boolean(review)} onClose={close} title={demo ? 'Update the public demo?' : 'Update this DEEPLOi installation?'}
      description={demo ? 'Portainer will replace the demo container. The public demo may briefly be unavailable.'
        : 'Portainer will redeploy this stack. The DEEPLOi console may be unavailable during the update.'}
      destructive actions={<>
        <Button variant="secondary" disabled={apply.isPending} onClick={close}>Cancel</Button>
        <Button variant="danger" loading={apply.isPending} disabled={!demo && !backupReady}
          onClick={() => apply.mutate(review)}>{demo ? 'Redeploy public demo' : 'Update DEEPLOi'}</Button>
      </>}>
      <div className="space-y-3">
        <p className="break-all font-mono text-sm">ghcr.io/archways404/deplj:{review?.version}</p>
        {!demo && <label className="flex min-h-10 items-center gap-2 text-sm">
          <input type="checkbox" checked={backupReady} onChange={(event) => setBackupReady(event.target.checked)} />
          I have a current DEEPLOi database backup and its master key.
        </label>}
        {apply.error && <ErrorState error={apply.error} />}
      </div>
    </Dialog>
  </Card>
}
