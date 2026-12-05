import { useEffect, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../lib/api'
import { formatTime } from '../lib/utils'
import { Button, ErrorState } from './ui'

const FLAG_BATCH_SIZE = 20

export function CheckGateReview({ environmentId, connection, review, onObservation }) {
  const [open, setOpen] = useState(false)
  if (!environmentId || !connection) return null

  return <details className="min-w-0 rounded-[var(--radius-sm)] border bg-surface-inset text-sm"
    onToggle={(event) => setOpen(event.currentTarget.open)}>
    <summary className="min-h-10 cursor-pointer break-words px-3 py-2.5 font-semibold">
      CheckGate flag status
    </summary>
    {open && <div className="grid gap-3 border-t px-3 py-3">
      {connection.status === 'connected'
        ? <FlagList key={connection.integration_id} environmentId={environmentId} connection={connection} review={review} onObservation={onObservation} />
        : <p className="text-sm text-muted">Test the linked CheckGate connection in Integrations to load its flags.</p>}
    </div>}
  </details>
}

function FlagList({ environmentId, connection, review, onObservation }) {
  const [visibleCount, setVisibleCount] = useState(FLAG_BATCH_SIZE)
  const query = new URLSearchParams({ connection_id: connection.integration_id })
  if (review) {
    query.set('review_id', review.id)
    query.set('runtime', review.runtime)
    if (review.policyRevision != null) query.set('policy_revision', review.policyRevision)
  }
  const flags = useQuery({
    queryKey: ['checkgate-review-flags', environmentId, connection.environment_id, query.toString()],
    queryFn: ({ signal }) => api(`/environments/${encodeURIComponent(environmentId)}/checkgate/flags?${query}`, { signal }),
    staleTime: 0,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  })
  const observation = flags.error ? null : flags.data?.observation
  useEffect(() => {
    onObservation?.(observation ?? null)
  }, [observation, onObservation])

  if (flags.isPending) return <p className="text-sm text-muted" role="status">Loading CheckGate flags…</p>
  if (flags.error) return <ErrorState error={flags.error} retry={flags.refetch} />

  const { items, checked_at: checkedAt } = flags.data
  return <>
    <div className="flex flex-wrap items-center justify-between gap-2">
      <p className="min-w-0 break-words text-xs text-muted" role="status">
        {connection.name}. Checked {formatTime(checkedAt)}
      </p>
      <Button size="sm" variant="secondary" loading={flags.isFetching} onClick={() => flags.refetch()}>Refresh flags</Button>
    </div>
    {items.length > 0 ? <>
      <p className="text-xs text-muted">Enabled flags can still be limited by rollout and targeting rules.</p>
      <ul className="divide-y rounded-[var(--radius-sm)] border bg-surface">
        {items.slice(0, visibleCount).map((flag) => <li key={flag.key} className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 px-3 py-2">
          <code className="min-w-0 break-all text-xs text-foreground">{flag.key}</code>
          <span className={flag.is_enabled ? 'text-xs font-medium text-success' : 'text-xs font-medium text-muted'}>
            {flag.is_enabled ? 'Enabled' : 'Disabled'}
          </span>
        </li>)}
      </ul>
      {visibleCount < items.length && <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-muted">Showing {visibleCount} of {items.length} flags</p>
        <Button size="sm" variant="secondary" onClick={() => setVisibleCount((count) => count + FLAG_BATCH_SIZE)}>Show more flags</Button>
      </div>}
    </> : <p className="text-sm text-muted">This CheckGate environment has no flags.</p>}
  </>
}
