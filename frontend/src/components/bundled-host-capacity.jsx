import { useQuery } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Card, ErrorState, Status } from './ui'

const gibibyte = 1024 ** 3
const capacityFormat = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 })

function capacityLabel(bytes) {
  return `${capacityFormat.format(bytes / gibibyte)} GiB`
}

export function BundledHostCapacity() {
  const capacity = useQuery({
    queryKey: ['bundled-host-capacity'],
    queryFn: () => api('/bundled-runtimes/capacity'),
    refetchInterval: 30000,
  })
  const snapshot = capacity.data?.snapshot
  const metrics = snapshot && [
    { label: 'Available memory', available: snapshot.memory_available_bytes, total: snapshot.memory_bytes, low: gibibyte },
    { label: 'Docker volume space', available: snapshot.disk_available_bytes, total: snapshot.disk_bytes, low: 5 * gibibyte },
  ]
  return <Card id="bundled-host-capacity" aria-labelledby="bundled-host-capacity-title" className="space-y-3 p-4">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 id="bundled-host-capacity-title" className="text-lg font-semibold">Bundled host capacity</h2>
        <p className="mt-1 text-sm text-muted">Check the Docker host or VM before creating another k3s cluster.</p>
      </div>
      <Button variant="secondary" size="sm" loading={capacity.isFetching} onClick={() => capacity.refetch()}>Refresh capacity</Button>
    </div>
    {capacity.error ? <ErrorState error={capacity.error} /> :
      metrics ? <dl className="grid gap-3 sm:grid-cols-2">
        {metrics.map((metric) => <div key={metric.label} className="rounded-[var(--radius-sm)] border p-3">
          <dt className="text-sm text-muted">{metric.label}</dt>
          <dd className="mt-1 flex flex-wrap items-center gap-2 text-sm font-semibold">
            {capacityLabel(metric.available)} of {capacityLabel(metric.total)}
            {metric.available < metric.low && <Status value="warning" />}
          </dd>
        </div>)}
      </dl> : <p role="status" className="text-sm text-muted">{capacity.isLoading ? 'Reading host capacity.' : 'The runtime controller has no recent capacity reading.'}</p>}
    {metrics?.some((metric) => metric.available < metric.low) &&
      <p className="text-sm text-muted">Free some resources before adding another cluster. The check flags less than 1 GiB of available memory or 5 GiB of Docker volume space.</p>}
  </Card>
}
