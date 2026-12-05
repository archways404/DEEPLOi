import { SmokeCheckResult } from './deployment-smoke-check'
import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useAuth } from '../app/providers'
import { api } from '../lib/api'
import { formatTime, shortSha } from '../lib/utils'
import { Button, Dialog, ErrorState, LoadingState, Status } from './ui'

export function KubernetesReleaseHistory({ clusterId, application }) {
  const { bootstrap } = useAuth()
  const [open, setOpen] = useState(false)
  const [selection, setSelection] = useState(null)
  const client = useQueryClient()
  const path = `/clusters/${encodeURIComponent(clusterId)}/applications/${encodeURIComponent(application.id)}/revisions`
  const key = ['kubernetes-revisions', application.id]
  const history = useQuery({ queryKey: key, queryFn: () => api(path), enabled: open })
  const rollback = useMutation({
    mutationFn: (id) => api(`${path}/${encodeURIComponent(id)}/rollback`, {
      method: 'POST', body: { confirm: `rollback:${id}` },
    }),
    onSuccess: async () => {
      setSelection(null)
      await Promise.all([
        client.invalidateQueries({ queryKey: key }),
        client.invalidateQueries({ queryKey: ['cluster-applications', clusterId] }),
      ])
    },
  })

  function close() {
    if (rollback.isPending) return
    setOpen(false)
    setSelection(null)
    rollback.reset()
  }

  if (bootstrap?.demo_mode) return null
  return <>
    <Button size="sm" variant="secondary" onClick={() => setOpen(true)}>Release history</Button>
    <Dialog open={open} onClose={close} title="Kubernetes release history"
      description={`${application.application} in ${application.namespace}`}
      actions={selection ? <>
        <Button variant="secondary" disabled={rollback.isPending} onClick={() => { setSelection(null); rollback.reset() }}>Back</Button>
        <Button variant="danger" loading={rollback.isPending} onClick={() => rollback.mutate(selection.id)}>Reapply revision</Button>
      </> : <Button variant="secondary" onClick={close}>Close</Button>}>
      {selection ? <div className="space-y-3">
        <p className="text-sm">Reapply the revision that became ready {formatTime(selection.ready_at)}.</p>
        <p className="text-sm text-muted">The saved configuration goes through the normal Kubernetes validation and readiness checks. Persistent data and database migrations require separate recovery.</p>
        {rollback.error && <ErrorState error={rollback.error} />}
      </div> : <div className="space-y-3">
        {rollback.isSuccess && <p role="status" className="flex items-center gap-2 text-sm"><Status value="queued" /> Revision queued for deployment.</p>}
        {history.isLoading && <LoadingState label="Reading release history" />}
        {history.error && <ErrorState error={history.error} retry={history.refetch} />}
        {history.data?.items.length === 0 && <p className="text-sm text-muted">A revision appears here after an application becomes ready.</p>}
        {history.data?.items.length > 0 && <ul className="divide-y rounded-[var(--radius-sm)] border">
          {history.data.items.map((revision) => <li key={revision.id} className="flex flex-wrap items-center justify-between gap-3 p-3">
            <div className="min-w-0">
              <p className="text-sm font-semibold">Ready {formatTime(revision.ready_at)}</p>
              <p className="break-all font-mono text-xs text-muted">{revision.commit_sha ? shortSha(revision.commit_sha) : revision.manifest_hash.slice(0, 12)}</p>
              {revision.blocked && <p className="mt-1 text-xs text-muted">{revision.blocked}</p>}
              <SmokeCheckResult check={revision.smoke_check} />
            </div>
            {!revision.blocked && <Button size="sm" variant="secondary" onClick={() => { rollback.reset(); setSelection(revision) }}>Review rollback</Button>}
          </li>)}
        </ul>}
      </div>}
    </Dialog>
  </>
}
