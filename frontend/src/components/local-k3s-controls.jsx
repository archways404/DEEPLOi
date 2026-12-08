import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Server } from 'lucide-react'
import { api } from '../lib/api'
import { Button, Card, Dialog, ErrorState, Input, Status } from './ui'

const impact = {
  stopped: {
    title: 'Stop local k3s',
    confirmation: 'stop local k3s',
    description: 'The Kubernetes API and all workloads on this cluster will go offline. Start it again to resume the same cluster with its existing data.',
  },
  removed: {
    title: 'Remove local k3s container',
    confirmation: 'remove local k3s',
    description: 'The Kubernetes API and all workloads on this cluster will go offline. DEEPLOi removes the k3s container and retains both data volumes, including local-path volumes, credentials, and node identity. Start recreates the container with that data.',
  },
}

const details = {
  pending: 'Waiting for the local runtime controller.',
  starting: 'Waiting for the k3s node to report Ready.',
  ready: 'The Kubernetes API is reachable and the node is Ready.',
  stopped: 'Workloads are offline. Start local k3s to resume with the retained volumes.',
  removed: 'The container is gone. Start local k3s to recreate it from the retained volumes.',
  error: 'Check the host Docker connection, k3s image access, and available disk space. DEEPLOi will retry the requested action.',
}

export function LocalK3sControls({ cluster }) {
  const client = useQueryClient()
  const [review, setReview] = useState(null)
  const [confirmation, setConfirmation] = useState('')
  const status = useQuery({
    queryKey: ['local-k3s'],
    queryFn: () => api('/local-k3s'),
    refetchInterval: 3000,
  })
  const operation = useMutation({
    mutationFn: (desired) => api('/local-k3s', { method: 'POST', body: { desired, confirmation } }),
    onSuccess: async () => {
      setReview(null)
      setConfirmation('')
      await client.invalidateQueries({ queryKey: ['local-k3s'] })
      await client.invalidateQueries({ queryKey: ['clusters'] })
    },
  })
  function reviewAction(action) {
    operation.reset()
    setConfirmation('')
    setReview(action)
  }
  const observation = status.data?.status
  const desired = status.data?.desired
  const pending = operation.isPending || observation === 'pending'
  const reviewInfo = review && impact[review]
  const unavailable = !observation || pending
  return <Card className="space-y-4">
    <div className="flex flex-wrap items-start justify-between gap-4">
      <div>
        <div className="flex flex-wrap items-center gap-2">
          <Server className="size-4 text-accent" aria-hidden="true" />
          <h2 className="font-semibold">Local k3s</h2>
          {observation && <Status value={observation} />}
        </div>
        <p className="mt-2 text-sm text-muted" role="status">{details[observation] || 'Reading local runtime status.'}</p>
        {cluster?.kubernetes_version && <p className="mt-1 text-xs text-muted">Last observed version <span className="font-mono">{cluster.kubernetes_version}</span></p>}
      </div>
      {status.data && <div className="flex flex-wrap gap-2">
        {desired !== 'running' && <Button disabled={unavailable} onClick={() => operation.mutate('running')}>Start local k3s</Button>}
        {desired === 'running' && observation === 'error' && <Button disabled={pending} onClick={() => operation.mutate('running')}>Retry startup</Button>}
        {(desired === 'running' || (desired === 'stopped' && observation === 'error')) &&
          <Button variant="secondary" disabled={unavailable} onClick={() => reviewAction('stopped')}>Stop</Button>}
        {(desired !== 'removed' || observation === 'error') &&
          <Button variant="secondary" disabled={unavailable} onClick={() => reviewAction('removed')}>Remove container</Button>}
      </div>}
    </div>
    {status.error && <ErrorState error={status.error} retry={status.refetch} />}
    {!review && operation.error && <ErrorState error={operation.error} />}
    {reviewInfo && <Dialog
      open
      title={reviewInfo.title}
      description={reviewInfo.description}
      destructive
      onClose={() => { if (!operation.isPending) setReview(null) }}
      actions={<>
        <Button variant="secondary" disabled={operation.isPending} onClick={() => setReview(null)}>Cancel</Button>
        <Button variant="danger" loading={operation.isPending} disabled={confirmation !== reviewInfo.confirmation} onClick={() => operation.mutate(review)}>{reviewInfo.title}</Button>
      </>}
    >
      <div className="space-y-3">
        <Input label="Type the confirmation phrase" value={confirmation} onChange={(event) => setConfirmation(event.target.value)} hint={reviewInfo.confirmation} disabled={operation.isPending} />
        {operation.error && <ErrorState error={operation.error} />}
      </div>
    </Dialog>}
  </Card>
}
