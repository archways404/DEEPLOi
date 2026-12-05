import { ReleaseComparison } from './release-comparison'
import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { formatTime } from '../lib/utils'
import { CheckGateReview } from './checkgate-review'
import { CheckGateLink } from './environment-checkgate'
import { RejectDeploymentDialog } from './reject-deployment-dialog'
import { api } from '../lib/api'
import { Button, Card, Dialog, ErrorState, LoadingState } from './ui'

export function KubernetesApprovals({ groupId, canResubmit }) {
  const path = `/project-groups/${encodeURIComponent(groupId)}/kubernetes-approvals`
  const key = ['kubernetes-approvals', groupId]
  const client = useQueryClient()
  const [action, setAction] = useState(null)
  const [flagObservation, setFlagObservation] = useState(null)
  const [notice, setNotice] = useState('')
  const requests = useQuery({ queryKey: key, queryFn: () => api(path), refetchInterval: 10_000 })
  const change = useMutation({
    mutationFn: ({ request, operation, reason }) => api(`${path}/${encodeURIComponent(request.id)}/${operation}`, { method: 'POST', body: reason ? { reason } : operation === 'approve' && flagObservation ? { checkgate_observation: flagObservation } : undefined }),
    onSuccess: async (_result, { operation }) => {
      await client.invalidateQueries({ queryKey: key })
      void client.invalidateQueries({ queryKey: ['approval-history', groupId] })
      setAction(null)
      setNotice(operation === 'approve' ? 'Approval recorded.' : operation === 'reject' ? 'Deployment rejected.' : 'Kubernetes deployment queued.')
    },
  })
  function close() {
    if (change.isPending) return
    setAction(null)
    change.reset()
  }

  return <section id="kubernetes-approvals" className="space-y-3" aria-labelledby="kubernetes-approvals-title">
    <h2 id="kubernetes-approvals-title" className="text-lg font-semibold">Kubernetes deployment approvals</h2>
    {notice && <p className="text-sm text-success" role="status">{notice}</p>}
    {requests.isLoading && <LoadingState label="Loading Kubernetes approvals" />}
    {requests.error && <ErrorState error={requests.error} retry={requests.refetch} />}
    {requests.data?.items.length === 0 && <p className="text-sm text-muted">No Kubernetes plans are awaiting deployment.</p>}
    {requests.data?.items.map((request) => <Card key={request.id} className="space-y-3">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 className="break-all font-semibold">{request.application} / {request.environment_name}</h3>
          <p className="break-all text-sm text-muted">{request.cluster_name} / {request.namespace}</p>
          <CheckGateLink connection={request.checkgate} />
        </div>
        {request.approval_expired || request.approval_rejected ? <span className="text-sm font-medium text-warning">{request.approval_rejected ? 'Deployment rejected' : 'Approval expired'}</span> :
          <div className="text-sm tabular-nums text-muted">
            <p>{request.approval_count} of {request.required_reviewers} approvals</p>
            {request.approval_expires_at && <p className="text-xs">Expires {formatTime(request.approval_expires_at * 1000)}</p>}
          </div>}
      </div>
      <ReleaseComparison id={request.id} kubernetes />
      <CheckGateReview environmentId={request.environment_id} connection={request.checkgate} />
      <details className="text-sm">
        <summary className="w-fit cursor-pointer font-medium">Plan details</summary>
        <dl className="mt-2 grid gap-2">
          <div><dt className="text-muted">Rendered plan SHA-256</dt><dd className="break-all font-mono text-xs">{request.manifest_hash}</dd></div>
          {request.commit_sha && <div><dt className="text-muted">Git commit</dt><dd className="break-all font-mono text-xs">{request.commit_sha}</dd></div>}
          {request.summary.images.map(({ name, image }) => <div key={name}><dt className="text-muted">{name} image</dt><dd className="break-all font-mono text-xs">{image}</dd></div>)}
          {request.summary.migrations.map(({ name, image }) => <div key={name}><dt className="text-muted">Migration {name}</dt><dd className="break-all font-mono text-xs">{image}</dd></div>)}
          {request.summary.components.map((component) => <div key={component.name}>
            <dt className="text-muted">{component.name} replicas</dt>
            <dd>{component.scaling?.mode === 'automatic' ? `${component.scaling.min_replicas} to ${component.scaling.max_replicas}` : component.replicas}</dd>
          </div>)}
        </dl>
      </details>
      <div className="flex flex-wrap items-center gap-2">
        {(request.approval_expired || request.approval_rejected) && canResubmit && <Link className="text-sm font-medium text-accent-strong underline" to={`/clusters?plan=true&environment=${encodeURIComponent(request.environment_id)}`}>Open planner to resubmit</Link>}
        {request.queued && !request.approval_rejected && <span className="text-sm text-muted">Apply queued</span>}
        {!request.approval_expired && !request.approval_rejected && request.approved && <span className="text-sm text-muted">You approved</span>}
        {request.can_approve && <Button size="sm" variant="secondary" onClick={() => { setFlagObservation(null); setAction({ request, operation: 'approve' }) }}>Approve plan</Button>}
        {request.can_reject && <Button size="sm" variant="secondary" onClick={() => setAction({ request, operation: 'reject' })}>Reject plan</Button>}
        {request.can_apply && <Button size="sm" onClick={() => setAction({ request, operation: 'apply' })}>Apply approved plan</Button>}
      </div>
    </Card>)}
    {action?.operation === 'reject' && <RejectDeploymentDialog
      target={`${action.request.application} / ${action.request.environment_name} on ${action.request.cluster_name}`}
      pending={change.isPending} error={change.error} onClose={close} onReject={(reason) => change.mutate({ ...action, reason })} />}
    {action && action.operation !== 'reject' && <Dialog open title={action.operation === 'approve' ? 'Approve Kubernetes plan?' : 'Apply approved Kubernetes plan?'}
      onClose={close}
      description={`${action.request.application} / ${action.request.environment_name} on ${action.request.cluster_name}`}
      actions={<>
        <Button variant="secondary" disabled={change.isPending} onClick={close}>Cancel</Button>
        <Button loading={change.isPending} onClick={() => change.mutate(action)}>{action.operation === 'approve' ? 'Approve plan' : 'Apply approved plan'}</Button>
      </>}>
      <p className="break-all font-mono text-xs text-muted">{action.request.manifest_hash}</p>
      {action.operation === 'approve' && <CheckGateReview environmentId={action.request.environment_id}
        connection={action.request.checkgate} review={{ id: action.request.id, runtime: 'kubernetes' }} onObservation={setFlagObservation} />}
      {change.error && <div className="mt-3"><ErrorState error={change.error} /></div>}
    </Dialog>}
  </section>
}
