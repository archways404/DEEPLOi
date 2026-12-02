import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import { formatTime } from '../lib/utils'
import { Button, Card, Dialog, ErrorState, Status } from './ui'

export function DepljUpdates() {
  const client = useQueryClient()
  const [review, setReview] = useState(null)
  const [backupReady, setBackupReady] = useState(false)
  const query = useQuery({ queryKey: ['deplj-updates'], queryFn: () => api('/updates'), refetchInterval: 60_000 })
  const check = useMutation({
    mutationFn: () => api('/updates/check', { method: 'POST' }),
    onSuccess: (payload) => {
      client.setQueryData(['deplj-updates'], payload)
      void client.invalidateQueries({ queryKey: ['issues'] })
    },
  })
  const apply = useMutation({
    mutationFn: (version) => api('/updates/apply', { method: 'POST', body: { version, confirm: `update:${version}` } }),
    onSuccess: () => setReview(null),
  })
  const update = query.data
  const release = update?.release
  function close() {
    if (apply.isPending) return
    setReview(null)
    apply.reset()
  }

  return <Card id="deplj-updates" className="space-y-3">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 className="text-lg font-semibold">DEPLj updates</h2>
        {update && <p className="mt-1 text-sm text-muted">Installed version {update.current_version}</p>}
      </div>
      {update?.enabled && <Button size="sm" variant="secondary" loading={check.isPending}
        onClick={() => check.mutate()}>Check for updates</Button>}
    </div>
    {query.error && <ErrorState error={query.error} retry={query.refetch} />}
    {check.error && <ErrorState error={check.error} />}
    {update && !update.enabled && <p className="text-sm text-muted">Release checks are disabled on this installation.</p>}
    {update?.enabled && !release && <p role="status" className="text-sm text-muted">Waiting for stable release information.</p>}
    {release && <div className="flex flex-wrap items-center gap-3">
      <Status value={update.available ? 'update_available' : 'up_to_date'} />
      <p className="text-sm text-muted">Stable version {release.version}. Checked {formatTime(release.checked_at)}.</p>
      <a href={release.notes_url} className="inline-flex min-h-9 items-center text-sm font-medium underline">Release notes</a>
      {update.available && update.portainer_ready &&
        <Button size="sm" onClick={() => { apply.reset(); setBackupReady(false); setReview(release.version) }}>Review update</Button>}
    </div>}
    {update?.available && !update.portainer_ready && <p className="text-sm text-muted">
      Redeploy the stack with <code>ghcr.io/archways404/deplj:{release.version}</code>. Configure a Portainer stack webhook to request updates here.
    </p>}
    {apply.isSuccess && <p role="status" className="text-sm text-muted">Portainer accepted the redeploy request. Refresh after DEPLj comes back to check the installed version.</p>}
    <Dialog open={Boolean(review)} onClose={close} title="Update this DEPLj installation?"
      description="Portainer will redeploy this stack. The DEPLj console may be unavailable during the update."
      destructive actions={<>
        <Button variant="secondary" disabled={apply.isPending} onClick={close}>Cancel</Button>
        <Button variant="danger" loading={apply.isPending} disabled={!backupReady}
          onClick={() => apply.mutate(review)}>Update DEPLj</Button>
      </>}>
      <div className="space-y-3">
        <p className="break-all font-mono text-sm">ghcr.io/archways404/deplj:{review}</p>
        <label className="flex min-h-10 items-center gap-2 text-sm">
          <input type="checkbox" checked={backupReady} onChange={(event) => setBackupReady(event.target.checked)} />
          I have a current DEPLj database backup and its master key.
        </label>
        {apply.error && <ErrorState error={apply.error} />}
      </div>
    </Dialog>
  </Card>
}
