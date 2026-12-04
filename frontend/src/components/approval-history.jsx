import { useInfiniteQuery } from '@tanstack/react-query'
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
      </li>)}
    </ol>}
    {history.hasNextPage && <Button variant="secondary" size="sm" loading={history.isFetchingNextPage} onClick={() => history.fetchNextPage()}>Load older activity</Button>}
  </Card>
}
