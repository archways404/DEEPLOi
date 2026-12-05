import { useState } from 'react'
import { useInfiniteQuery, useQuery } from '@tanstack/react-query'
import { api } from '../lib/api'
import { formatTime, shortSha } from '../lib/utils'
import { Button, Card, ErrorState, LoadingState } from './ui'

const labels = {
  'deployment_approval.approve': 'Docker/Compose release approved',
  'deployment_approval.reject': 'Docker/Compose release rejected',
  'deployment_approval.renew': 'Docker/Compose review reopened',
  'kubernetes_approval.request': 'Kubernetes review requested',
  'kubernetes_approval.approve': 'Kubernetes plan approved',
  'kubernetes_approval.reject': 'Kubernetes plan rejected',
  'kubernetes_approval.apply': 'Kubernetes apply queued',
}

export function ApprovalHistory({ groupId }) {
  const path = `/project-groups/${encodeURIComponent(groupId)}/approval-history`
  const history = useInfiniteQuery({
    queryKey: ['approval-history', groupId],
    queryFn: ({ pageParam }) => api(pageParam == null ? path : `${path}?before=${pageParam}`),
    initialPageParam: null,
    getNextPageParam: (lastPage) => lastPage.next_before ?? undefined,
    refetchInterval: 20_000,
  })
  const entries = history.data?.pages.flatMap((page) => page.items) ?? []

  return <Card className="space-y-3">
    <h2 className="text-lg font-semibold">Approval history</h2>
    {history.isLoading && <LoadingState label="Loading approval history" />}
    {history.error && <ErrorState error={history.error} retry={history.refetch} />}
    {history.data && entries.length === 0 && <p className="text-sm text-muted">No deployment review activity yet.</p>}
    {entries.length > 0 && <ol className="divide-y" aria-label="Deployment review activity">
      {entries.map((entry) => <li key={entry.id} className="space-y-1 py-3">
        <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
          <h3 className="text-sm font-semibold">{labels[entry.action] ?? entry.action}</h3>
          <time className="text-xs tabular-nums text-muted" dateTime={entry.created_at}>{formatTime(entry.created_at)}</time>
        </div>
        <p className="break-all text-sm text-muted">
          {entry.subject ?? entry.target_id}{entry.environment && ` / ${entry.environment}`}
          {entry.revision && <> / <code title={entry.revision}>{shortSha(entry.revision)}</code></>}
        </p>
        <p className="break-all text-xs text-muted">{entry.actor ?? 'Former user'}</p>
        {entry.reason && <p className="whitespace-pre-wrap break-words text-sm text-foreground">{entry.reason}</p>}
        {entry.flag_observation_id && <FlagObservation groupId={groupId} id={entry.flag_observation_id} />}
      </li>)}
    </ol>}
    {history.hasNextPage && <Button variant="secondary" size="sm" loading={history.isFetchingNextPage} onClick={() => history.fetchNextPage()}>Load older activity</Button>}
  </Card>
}

function FlagObservation({ groupId, id }) {
  const [open, setOpen] = useState(false)
  const observation = useQuery({
    enabled: open,
    queryKey: ['approval-flag-observation', groupId, id],
    queryFn: ({ signal }) => api(`/project-groups/${encodeURIComponent(groupId)}/flag-observations/${encodeURIComponent(id)}`, { signal }),
    staleTime: 0,
    gcTime: 0,
    retry: false,
  })
  const data = observation.data
  return <details onToggle={(event) => setOpen(event.currentTarget.open)} className="mt-2 rounded border bg-surface-inset text-sm">
    <summary className="min-h-10 cursor-pointer px-3 py-2.5 font-semibold">CheckGate flags at approval</summary>
    {open && <div className="grid gap-3 border-t px-3 py-3">
      {observation.isPending && <p role="status" className="text-muted">Loading saved flag states…</p>}
      {observation.error && <ErrorState error={observation.error} retry={observation.refetch} />}
      {data && <>
        <p className="text-xs text-muted">Reviewed {formatTime(data.observed_at)}</p>
        <div className="grid gap-2 sm:grid-cols-2">
          <div className="min-w-0">
            <h4 className="font-semibold">Saved states</h4>
            <ul className="mt-1 max-h-56 divide-y overflow-auto">
              {data.items.map((item) => <li className="flex flex-wrap justify-between gap-2 py-1 text-xs" key={item.key}><code className="break-all">{item.key}</code>{flagState(item.is_enabled)}</li>)}
            </ul>
            {data.items.length === 0 && <p className="mt-1 text-xs text-muted">No flags at review time.</p>}
          </div>
          <div className="min-w-0">
            <h4 className="font-semibold">Changes since review</h4>
            {data.detail ? <p className="mt-1 text-xs text-muted">{data.detail}</p> : data.changes.length ?
              <ul className="mt-1 max-h-56 divide-y overflow-auto">{data.changes.map((item) => <li key={item.key} className="py-1 text-xs">
                <code className="break-all">{item.key}</code><p className="text-muted">{flagState(item.before)} → {flagState(item.now)}</p>
              </li>)}</ul> : <p className="mt-1 text-xs text-muted">No changes in the current snapshot.</p>}
          </div>
        </div>
        <Button size="sm" variant="secondary" className="w-fit" loading={observation.isFetching} onClick={() => observation.refetch()}>Refresh comparison</Button>
      </>}
    </div>}
  </details>
}

function flagState(enabled) {
  return enabled == null ? 'Absent' : enabled ? 'Enabled' : 'Disabled'
}
