import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../lib/api'
import { formatTime, shortSha } from '../lib/utils'
import { Button, ErrorState, LoadingState } from './ui'

const outcomes = {
  queued: 'Docker release queued',
  queued_preview: 'Branch preview release queued',
  preview_expired: 'Branch preview expired after branch deletion',
  preview_destination_unavailable: 'Preview Docker destination unavailable',
  preview_cleanup_pending: 'Previous preview cleanup pending',
  preview_placement_changed: 'Preview placement changed',
  preview_limit_reached: 'Branch preview limit reached',
  queued_kubernetes_review: 'Kubernetes review requested',
  ignored_duplicate_release: 'Release already exists',
  ignored_no_environment: 'No matching push environment',
}

export function GitHubPushHistory({ projectId }) {
  const [open, setOpen] = useState(false)
  const deliveries = useQuery({
    queryKey: ['github-push-history', projectId],
    queryFn: () => api(`/projects/${encodeURIComponent(projectId)}/webhook-deliveries`),
    enabled: open,
  })

  return <details className="rounded-[var(--radius-md)] border" onToggle={(event) => setOpen(event.currentTarget.open)}>
    <summary className="min-h-11 cursor-pointer px-4 py-3 text-sm font-semibold">Recent push deliveries</summary>
    {open && <div className="space-y-3 border-t p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-sm text-muted">The latest 25 branch pushes processed for this source.</p>
        <Button size="sm" variant="secondary" loading={deliveries.isFetching} onClick={() => deliveries.refetch()}>Refresh deliveries</Button>
      </div>
      {deliveries.isPending ? <LoadingState label="Loading push deliveries" />
        : deliveries.error ? <ErrorState error={deliveries.error} />
        : deliveries.data.items.length === 0 ? <p className="text-sm text-muted">No pushes recorded yet. Send a push or check recent deliveries in GitHub.</p>
        : <ul className="divide-y rounded border" aria-label="Push deliveries">
          {deliveries.data.items.map((item) => <li key={item.delivery_id} className="space-y-1 px-3 py-2">
            <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
              <span className="text-sm font-medium">{outcomes[item.result] || 'Push processed'}</span>
              <time dateTime={item.received_at} className="text-xs tabular-nums text-muted">{formatTime(item.received_at)}</time>
            </div>
            <p className="break-all font-mono text-xs text-muted">
              {(item.ref_name || '').replace(/^refs\/heads\//, '')}{item.commit_sha && <> / <span title={item.commit_sha}>{shortSha(item.commit_sha)}</span></>}
            </p>
            <p className="break-all text-xs text-muted">Delivery <code>{item.delivery_id}</code></p>
            {item.release_id && <Link className="inline-flex min-h-8 items-center text-sm font-medium text-accent-strong underline" to={`/projects/${encodeURIComponent(projectId)}/releases/${encodeURIComponent(item.release_id)}`}>Open release</Link>}
          </li>)}
        </ul>}
    </div>}
  </details>
}
